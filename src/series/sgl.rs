use {
    serde_with::NoneAsEmptyString,
    crate::{
        event::{
            Data,
            InfoError,
        },
        prelude::*,
    },
};

/// Rate limit once per minute according to DMs with tsigma6
const ONLINE_RATE_LIMIT: Duration = Duration::from_mins(1);
/// 120 requests a minute according to <https://onsite.speedgaming.org/api/docs>
const IN_PERSON_RATE_LIMIT: Duration = Duration::from_millis(500);

static ONLINE_CACHE: LazyLock<Mutex<(Instant, OnlineSchedule)>> = LazyLock::new(|| Mutex::new((Instant::now() + ONLINE_RATE_LIMIT, OnlineSchedule::default())));
static IN_PERSON_CACHE: LazyLock<Mutex<(Instant, InPersonSchedule)>> = LazyLock::new(|| Mutex::new((Instant::now() + IN_PERSON_RATE_LIMIT, InPersonSchedule::default())));

#[derive(Clone, Deserialize)]
pub(crate) struct RestreamMatch {
    players: Vec<OnlinePlayer>,
    pub(crate) id: i64,
    title: String,
}

impl RestreamMatch {
    /// Returns `None` if `self` matches `race`, or the reason for mismatch.
    pub(crate) async fn mismatch_reason(&self, transaction: &mut Transaction<'_, Postgres>, http_client: &reqwest::Client, race: &Race) -> Result<Option<String>, cal::Error> {
        Ok(if race.phase.as_ref().is_some_and(|phase| phase == "Qualifier") {
            let Some((_, match_round)) = regex_captures!("^Qualifier #([0-9]+)$", &self.title) else { return Ok(Some(format!("non-qualifier title: {:?}", self.title))) };
            if let Some(race_round) = &race.round {
                (race_round != match_round).then(|| format!("qualifier number mismatch (MH: {race_round}, SG: {match_round})"))
            } else {
                Some(format!("MH qualifier without round"))
            }
        } else {
            match &race.entrants {
                Entrants::Open => Some(format!("unsupported MH entrants kind: Open")),
                Entrants::Count { .. } => Some(format!("unsupported MH entrants kind: Count")),
                Entrants::Named(_) => Some(format!("unsupported MH entrants kind: Named")),
                Entrants::Two(entrants) => if self.players.len() == 2 {
                    let mut permutation_errors = Vec::default();
                    'permutations: for players in self.players.iter().permutations(2) {
                        for (entrant, player) in entrants.iter().zip_eq(players) {
                            if let Some(reason) = player.mismatch_reason(&mut *transaction, http_client, entrant).await? {
                                permutation_errors.push(reason);
                                continue 'permutations
                            }
                        }
                        return Ok(None)
                    }
                    Some(format!("no match on entrants, permutations:{}", permutation_errors.into_iter().map(|e| format!("\n• {e}")).collect::<String>()))
                } else {
                    Some(format!("entrant count mismatch (MH: 2, SG: {}", self.players.len()))
                },
                Entrants::Three(entrants) => if self.players.len() == 3 {
                    let mut permutation_errors = Vec::default();
                    'permutations: for players in self.players.iter().permutations(3) {
                        for (entrant, player) in entrants.iter().zip_eq(players) {
                            if let Some(reason) = player.mismatch_reason(&mut *transaction, http_client, entrant).await? {
                                permutation_errors.push(reason);
                                continue 'permutations
                            }
                        }
                        return Ok(None)
                    }
                    Some(format!("no match on entrants, permutations:{}", permutation_errors.into_iter().map(|e| format!("\n• {e}")).collect::<String>()))
                } else {
                    Some(format!("entrant count mismatch (MH: 3, SG: {}", self.players.len()))
                },
            }
        })
    }
}

impl fmt::Display for RestreamMatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.title.is_empty(), self.players.is_empty()) {
            (false, false) => write!(f, "{}, {}", self.title, self.players.iter().map(|player| &player.streaming_from).format(" vs ")),
            (false, true) => self.title.fmt(f),
            (true, false) => write!(f, "{}", self.players.iter().map(|player| &player.streaming_from).format(" vs ")),
            (true, true) => write!(f, "no info"),
        }
    }
}

#[derive(Clone, Deserialize)]
struct RestreamChannel {
    language: Language,
    slug: String,
}

#[serde_as]
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OnlinePlayer {
    #[serde_as(as = "NoneAsEmptyString")]
    discord_id: Option<UserId>,
    streaming_from: String,
}

impl OnlinePlayer {
    /// Returns `None` if `self` matches `entrant`, or the reason for mismatch.
    async fn mismatch_reason(&self, transaction: &mut Transaction<'_, Postgres>, http_client: &reqwest::Client, entrant: &Entrant) -> Result<Option<String>, cal::Error> {
        Ok(match entrant {
            Entrant::MidosHouseTeam(team) => if let Ok(member) = team.members(transaction).await?.into_iter().exactly_one() {
                match (&member.discord, member.racetime_user_data(http_client).await?) {
                    (None, None) => Some(format!("MH entrant with no comparable user data")),
                    (None, Some(None)) => Some(format!("racetime.gg user is not public or does not exist")),
                    (None, Some(Some(user_data))) => if let Some(twitch_name) = user_data.twitch_name {
                        (!twitch_name.eq_ignore_ascii_case(&self.streaming_from)).then(|| format!("no match on Twitch username (MH: {twitch_name}, SG: {})", self.streaming_from))
                    } else {
                        Some(format!("racetime.gg user has no Twitch channel"))
                    },
                    (Some(discord), None) => (self.discord_id != Some(discord.id)).then(|| format!("no match on Discord ID (MH: {:?}, SG: {:?}) and MH user is not linked to racetime.gg", discord.id, self.discord_id)),
                    (Some(discord), Some(None)) => (self.discord_id != Some(discord.id)).then(|| format!("no match on Discord ID (MH: {:?}, SG: {:?}) and racetime.gg user is not public or does not exist", discord.id, self.discord_id)),
                    (Some(discord), Some(Some(user_data))) => if self.discord_id == Some(discord.id) {
                        None
                    } else if let Some(twitch_name) = user_data.twitch_name {
                        (!twitch_name.eq_ignore_ascii_case(&self.streaming_from)).then(|| format!("no match on Discord ID (MH: {:?}, SG: {:?}) or Twitch username (MH: {twitch_name}, SG: {})", discord.id, self.discord_id, self.streaming_from))
                    } else {
                        Some(format!("no match on Discord ID (MH: {:?}, SG: {:?}) and racetime.gg user has no Twitch channel", discord.id, self.discord_id))
                    },
                }
            } else {
                Some(format!("MH team has multiple members"))
            },
            Entrant::MidosHouseTeamMember { member, .. } => match (&member.discord, member.racetime_user_data(http_client).await?) {
                (None, None) => Some(format!("MH entrant with no comparable user data")),
                (None, Some(None)) => Some(format!("racetime.gg user is not public or does not exist")),
                (None, Some(Some(user_data))) => if let Some(twitch_name) = user_data.twitch_name {
                    (!twitch_name.eq_ignore_ascii_case(&self.streaming_from)).then(|| format!("no match on Twitch username (MH: {twitch_name}, SG: {})", self.streaming_from))
                } else {
                    Some(format!("racetime.gg user has no Twitch channel"))
                },
                (Some(discord), None) => (self.discord_id != Some(discord.id)).then(|| format!("no match on Discord ID (MH: {:?}, SG: {:?}) and MH user is not linked to racetime.gg", discord.id, self.discord_id)),
                (Some(discord), Some(None)) => (self.discord_id != Some(discord.id)).then(|| format!("no match on Discord ID (MH: {:?}, SG: {:?}) and racetime.gg user is not public or does not exist", discord.id, self.discord_id)),
                (Some(discord), Some(Some(user_data))) => if self.discord_id == Some(discord.id) {
                    None
                } else if let Some(twitch_name) = user_data.twitch_name {
                    (!twitch_name.eq_ignore_ascii_case(&self.streaming_from)).then(|| format!("no match on Discord ID (MH: {:?}, SG: {:?}) or Twitch username (MH: {twitch_name}, SG: {})", discord.id, self.discord_id, self.streaming_from))
                } else {
                    Some(format!("no match on Discord ID (MH: {:?}, SG: {:?}) and racetime.gg user has no Twitch channel", discord.id, self.discord_id))
                },
            },
            Entrant::Discord { id, twitch_username: None, .. } => (self.discord_id != Some(*id)).then(|| format!("no match on Discord ID (MH: {id:?}, SG: {:?})", self.discord_id)),
            Entrant::Discord { id, twitch_username: Some(twitch_name), .. } => (self.discord_id != Some(*id) && !twitch_name.eq_ignore_ascii_case(&self.streaming_from)).then(|| format!("no match on Discord ID (MH: {id:?}, SG: {:?}) or Twitch username (MH: {twitch_name}, SG: {})", self.discord_id, self.streaming_from)),
            Entrant::Named { twitch_username: None, .. } => Some(format!("MH entrant with no comparable user data")),
            Entrant::Named { twitch_username: Some(twitch_name), .. } => (!twitch_name.eq_ignore_ascii_case(&self.streaming_from)).then(|| format!("no match on Twitch username (MH: {twitch_name}, SG: {})", self.streaming_from)),
        })
    }
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Restream {
    match1: Option<RestreamMatch>,
    match2: Option<RestreamMatch>,
    channels: Vec<RestreamChannel>,
    timezone: String,
    when_countdown: Timestamp,
}

impl Restream {
    pub(crate) fn into_matches(self) -> impl Iterator<Item = RestreamMatch> {
        self.match1.into_iter().chain(self.match2)
    }

    pub(crate) fn matches(&self) -> impl Iterator<Item = &RestreamMatch> {
        self.match1.iter().chain(&self.match2)
    }

    pub(crate) async fn update_race<'a>(&self, db_pool: &PgPool, mut transaction: Transaction<'a, Postgres>, discord_ctx: &DiscordCtx, event: &Data<'_>, cal_event: &mut cal::Event, id: i64) -> Result<Transaction<'a, Postgres>, event::Error> {
        if !cal_event.race.schedule_locked
            && !cal_event.race.has_any_room() // don't mess with starting time if room already open; allow configuring vod URLs after the end of a restream
            && self.timezone.is_empty() // timezone is a freeform text field. When non-empty, the when_countdown timestamp is essentially meaningless (it is the timestamp entered by the user, reinterpreted as America/New_York and then converted to UTC). A tournament organizer will later fix the timestamp and clear the timezone field
        {
            cal_event.race.source = match mem::replace(&mut cal_event.race.source, cal::Source::Manual) {
                cal::Source::Manual | cal::Source::SpeedGamingOnline { id: _ } => cal::Source::SpeedGamingOnline { id },
                cal::Source::StartGG { event, set } | cal::Source::StartGGSpeedGamingOnline { event, set, id: _ } => cal::Source::StartGGSpeedGamingOnline { event, set, id },
                source => panic!("unexpected race source: {source:?}"),
            };
            let schedule_changed = match cal_event.race.schedule {
                RaceSchedule::Live { start, .. } => (start != self.when_countdown).then_some(true),
                _ => Some(false),
            };
            cal_event.race.schedule.set_live_start(self.when_countdown);
            if let Some(was_scheduled) = schedule_changed {
                use crate::discord_bot::*;

                if self.when_countdown - Timestamp::now() < SignedDuration::from_mins(30) {
                    let (global, racetime_host) = {
                        let data = discord_ctx.data.read().await;
                        (
                            data.get::<GlobalState>().expect("global state missing from Discord context").clone(),
                            data.get::<RacetimeHost>().expect("racetime.gg host missing from Discord context").clone(),
                        )
                    };
                    lock!(new_room_lock = global.new_room_lock; {
                        if let Some((_, msg, allowed_mentions)) = racetime_bot::create_room(&mut transaction, &global, &racetime_host, cal_event, &event, "sgl::Restream::update_race").await? {
                            if let Some(channel) = event.discord_race_room_channel {
                                if let Some(thread) = cal_event.race.scheduling_thread {
                                    thread.send_message(discord_ctx, {
                                        let mut msg = CreateMessage::default().content(&msg);
                                        if let Some(allowed_mentions) = allowed_mentions { msg = msg.allowed_mentions(allowed_mentions) }
                                        msg
                                    }).await?;
                                    channel.send_message(discord_ctx, CreateMessage::default().content(msg).allowed_mentions(CreateAllowedMentions::default())).await?;
                                } else {
                                    channel.send_message(discord_ctx, {
                                        let mut msg = CreateMessage::default().content(msg);
                                        if let Some(allowed_mentions) = allowed_mentions { msg = msg.allowed_mentions(allowed_mentions) }
                                        msg
                                    }).await?;
                                }
                            } else if let Some(thread) = cal_event.race.scheduling_thread {
                                thread.send_message(discord_ctx, {
                                    let mut msg = CreateMessage::default().content(msg);
                                    if let Some(allowed_mentions) = allowed_mentions { msg = msg.allowed_mentions(allowed_mentions) }
                                    msg
                                }).await?;
                            } else if let Some(channel) = event.discord_organizer_channel {
                                channel.say(discord_ctx, msg).await?;
                            } else {
                                FENHL.create_dm_channel(discord_ctx).await?.say(discord_ctx, msg).await?;
                            }
                        } else {
                            let mut response_content = MessageBuilder::default();
                            response_content.push(if let Some(game) = cal_event.race.game { format!("Game {game}") } else { format!("This race") });
                            response_content.push(if was_scheduled { " has been rescheduled for " } else { " is now scheduled for " });
                            response_content.push_timestamp_jiff(self.when_countdown, serenity_utils::message::TimestampStyle::LongDateTime);
                            let msg = response_content
                                .push(". The race room will be opened momentarily.")
                                .build();
                            if let Some(thread) = cal_event.race.scheduling_thread {
                                thread.say(discord_ctx, msg).await?;
                            } else if let Some(channel) = event.discord_organizer_channel {
                                channel.say(discord_ctx, msg).await?;
                            } else {
                                FENHL.create_dm_channel(discord_ctx).await?.say(discord_ctx, msg).await?;
                            }
                        }
                        cal_event.race.save(&mut transaction).await?;
                        transaction.commit().await?;
                        transaction = db_pool.begin().await?;
                    })
                } else {
                    cal_event.race.save(&mut transaction).await?;
                    let overlapping_maintenance_windows = match cal_event.should_create_room(&mut transaction, &event).await? {
                        RaceHandleMode::None | RaceHandleMode::Notify => Vec::default(),
                        RaceHandleMode::RaceTime => sqlx::query!(r#"SELECT start AS "start: jiff_sqlx::Timestamp", end_time AS "end_time: jiff_sqlx::Timestamp", kind AS "kind: MaintenanceKind" FROM maintenance_windows WHERE start < $1 AND end_time > $2"#, (self.when_countdown + cal_event.estimated_duration()).to_sqlx() as _, (self.when_countdown - SignedDuration::from_mins(30)).to_sqlx() as _)
                            .fetch(&mut *transaction)
                            .map_ok(|row| (row.start..row.end_time, row.kind))
                            .try_collect().await?,
                        RaceHandleMode::AsyncForm => sqlx::query!(r#"SELECT start AS "start: jiff_sqlx::Timestamp", end_time AS "end_time: jiff_sqlx::Timestamp", kind AS "kind: MaintenanceKind" FROM maintenance_windows WHERE start < $1 AND end_time > $2 AND kind != 'racetime'"#, (self.when_countdown + cal_event.estimated_duration()).to_sqlx() as _, (self.when_countdown - SignedDuration::from_mins(30)).to_sqlx() as _)
                            .fetch(&mut *transaction)
                            .map_ok(|row| (row.start..row.end_time, row.kind))
                            .try_collect().await?,
                    };
                    transaction.commit().await?;
                    transaction = db_pool.begin().await?;
                    if let Some(thread) = cal_event.race.scheduling_thread {
                        let msg = if let French = event.language
                            && cal_event.race.game.is_none()
                            && overlapping_maintenance_windows.is_empty()
                        {
                            MessageBuilder::default()
                                .push("Votre race a été planifiée pour le ")
                                .push_timestamp_jiff(self.when_countdown, serenity_utils::message::TimestampStyle::LongDateTime)
                                .push('.')
                                .build()
                        } else {
                            let mut response_content = MessageBuilder::default();
                            response_content.push(if let Some(game) = cal_event.race.game { format!("Game {game}") } else { format!("This race") });
                            response_content.push(if was_scheduled { " has been rescheduled for " } else { " is now scheduled for " });
                            response_content.push_timestamp_jiff(self.when_countdown, serenity_utils::message::TimestampStyle::LongDateTime);
                            response_content.push('.');
                            for (window, kind) in overlapping_maintenance_windows {
                                response_content.push_line("");
                                response_content.push_bold("Warning:");
                                response_content.push(" this race may overlap with ");
                                response_content.push(kind.to_string());
                                response_content.push(" maintenance planned for ");
                                response_content.push_timestamp_jiff(window.start, serenity_utils::message::TimestampStyle::ShortDateTime);
                                response_content.push(" until ");
                                response_content.push_timestamp_jiff(window.end, serenity_utils::message::TimestampStyle::ShortDateTime);
                                response_content.push('.');
                            }
                            response_content.build()
                        };
                        thread.say(discord_ctx, msg).await?;
                    }
                }
            }
            let mut video_urls = HashMap::default();
            for language in all() {
                if let Some(channel) = self.channels.iter().find(|channel| channel.language == language) {
                    if channel.slug != "norestream" {
                        let video_url = format!("https://twitch.tv/{}", channel.slug);
                        video_urls.insert(language, Url::parse(&video_url)?);
                        if (event.event.ends_with("onl") || event.event.ends_with("ss")) && !cal_event.race.video_urls.contains_key(&language) {
                            let volunteer_role = RoleId::new(1089372484836524122);
                            let mut msg = MessageBuilder::default();
                            msg.mention(&volunteer_role);
                            cal_event.format_discord(&mut transaction, Some(GuildId::new(1088872810719486143)), English, &mut msg).await?;
                            msg.push(" (scheduled for ");
                            msg.push_timestamp_jiff(self.when_countdown, serenity_utils::message::TimestampStyle::LongDateTime);
                            msg.push(") has been confirmed for ");
                            msg.push(language.english_indefinite_article());
                            msg.push(' ');
                            msg.push(language.to_string());
                            msg.push(" restream on <");
                            msg.push_safe(video_url);
                            msg.push(">, please sign up at <https://speedgaming.org/");
                            if language != English {
                                msg.push(language.short_code());
                                msg.push('/');
                            }
                            let SchedulingBackend::SpeedGamingOnline(speedgaming_slug) = event.scheduling_backend(&mut transaction).await? else { return Err(event::Error::NonSpeedGamingRace) };
                            msg.push(speedgaming_slug);
                            msg.push("/crew> to volunteer.");
                            ChannelId::new(1088885894666256414).send_message(discord_ctx, CreateMessage::default().content(&msg.build()).allowed_mentions(CreateAllowedMentions::default().roles(iter::once(volunteer_role)))).await?;
                        }
                        //TODO register restreamer, if any
                    }
                }
            }
            cal_event.race.video_urls = video_urls;
        }
        Ok(transaction)
    }
}

type OnlineSchedule = Vec<Restream>;

#[derive(Debug, thiserror::Error, IsNetworkError)]
pub(crate) enum OnlineScheduleError {
    #[error(transparent)] Reqwest(#[from] reqwest::Error),
    #[error(transparent)] ResponseJson(#[from] wheel::traits::ResponseJsonError),
    #[error(transparent)] ResponseStatus(#[from] wheel::traits::ResponseStatusError),
}

pub(crate) async fn online_schedule(http_client: &reqwest::Client, event_slug: &str) -> Result<OnlineSchedule, OnlineScheduleError> {
    let now = Timestamp::now();
    lock!(cache = ONLINE_CACHE; {
        let (ref mut next_request, ref mut cache) = *cache;
        if *next_request <= Instant::now() {
            *cache = http_client.get("https://speedgaming.org/api/schedule")
                .query(&[
                    ("event", event_slug),
                    ("from", &now.to_string()), // no need to look for races created in the past minute since filters by start time with stream delay
                    ("to", &(now + SignedDuration::from_hours(365 * 24)).to_string()), // required because the default is some very short interval (less than 1 week)
                ])
                .send().await?
                .detailed_error_for_status().await?
                .json_with_text_in_error().await?;
            *next_request = Instant::now() + ONLINE_RATE_LIMIT;
        }
        Ok(cache.clone())
    })
}

#[derive(Clone, Deserialize)]
pub(crate) struct InPersonMatch {
    pub(crate) id: i64,
    generated_seed: Option<GeneratedSeed>,
    scheduled_at: Timestamp,
    finished_at: Option<Timestamp>,
    pub(crate) players: Vec<InPersonPlayer>,
}

impl InPersonMatch {
    pub(crate) async fn matches(&self, transaction: &mut Transaction<'_, Postgres>, race: &Race) -> Result<bool, cal::Error> {
        Ok(match &race.entrants {
            Entrants::Open | Entrants::Count { .. } | Entrants::Named(_) => false,
            Entrants::Two(entrants) => {
                if self.players.len() == 2 {
                    'permutations: for players in self.players.iter().permutations(2) {
                        for (entrant, player) in entrants.iter().zip_eq(players) {
                            if !player.matches(&mut *transaction, entrant).await? {
                                continue 'permutations
                            }
                        }
                        return Ok(true)
                    }
                }
                false
            }
            Entrants::Three(entrants) => {
                if self.players.len() == 3 {
                    'permutations: for players in self.players.iter().permutations(3) {
                        for (entrant, player) in entrants.iter().zip_eq(players) {
                            if !player.matches(&mut *transaction, entrant).await? {
                                continue 'permutations
                            }
                        }
                        return Ok(true)
                    }
                }
                false
            }
        })
    }

    pub(crate) async fn update_race<'a>(&self, db_pool: &PgPool, mut transaction: Transaction<'a, Postgres>, discord_ctx: &DiscordCtx, event: &Data<'_>, cal_event: &mut cal::Event) -> Result<Transaction<'a, Postgres>, event::Error> {
        if !cal_event.race.schedule_locked {
            if let Some(finished_at) = self.finished_at {
                if let Some(end) = cal_event.end_mut() {
                    if end.is_none() {
                        *end = Some(finished_at);
                        cal_event.race.save(&mut transaction).await?;
                        transaction.commit().await?;
                        transaction = db_pool.begin().await?;
                    }
                }
            }
            if !cal_event.race.has_any_room() { // don't mess with starting time if room already open; allow configuring vod URLs after the end of a restream
                cal_event.race.source = match mem::replace(&mut cal_event.race.source, cal::Source::Manual) {
                    cal::Source::Manual | cal::Source::SpeedGamingInPerson { id: _ } => cal::Source::SpeedGamingInPerson { id: self.id },
                    cal::Source::StartGG { event, set } | cal::Source::StartGGSpeedGamingInPerson { event, set, id: _ } => cal::Source::StartGGSpeedGamingInPerson { event, set, id: self.id },
                    source => panic!("unexpected race source: {source:?}"),
                };
                let schedule_changed = match cal_event.race.schedule {
                    RaceSchedule::Live { start, .. } => (start != self.scheduled_at).then_some(true),
                    _ => Some(false),
                };
                cal_event.race.schedule.set_live_start(self.scheduled_at);
                if let Some(was_scheduled) = schedule_changed {
                    cal_event.race.save(&mut transaction).await?;
                    transaction.commit().await?;
                    transaction = db_pool.begin().await?;
                    if let Some(thread) = cal_event.race.scheduling_thread {
                        let msg = if let French = event.language
                            && cal_event.race.game.is_none()
                            && self.scheduled_at - Timestamp::now() >= SignedDuration::from_mins(30)
                        {
                            MessageBuilder::default()
                                .push("Votre race a été planifiée pour le ")
                                .push_timestamp_jiff(self.scheduled_at, serenity_utils::message::TimestampStyle::LongDateTime)
                                .push('.')
                                .build()
                        } else {
                            let mut response_content = MessageBuilder::default();
                            if self.scheduled_at - Timestamp::now() < SignedDuration::from_mins(30) {
                                for entrant in cal_event.active_entrants() {
                                    response_content.mention_entrant_long(&mut transaction, thread.to_channel(discord_ctx).await?.guild().map(|channel| channel.guild_id), entrant).await?;
                                    response_content.push(' ');
                                }
                            }
                            response_content.push(if let Some(game) = cal_event.race.game { format!("Game {game}") } else { format!("This race") });
                            response_content.push(if was_scheduled { " has been rescheduled for " } else { " is now scheduled for " });
                            response_content.push_timestamp_jiff(self.scheduled_at, serenity_utils::message::TimestampStyle::LongDateTime);
                            response_content.push('.');
                            if self.scheduled_at - Timestamp::now() < SignedDuration::from_mins(30) {
                                response_content.push(" Please get your equipment and report to the tournament room.");
                            }
                            response_content.build()
                        };
                        thread.say(discord_ctx, msg).await?;
                    }
                }
            }
            if let Some(GeneratedSeed { seed_url }) = &self.generated_seed {
                let _ = seed_url; //TODO backup seed and associate with race
            }
        }
        Ok(transaction)
    }
}

#[derive(Clone, Deserialize)]
struct GeneratedSeed {
    seed_url: Url,
}

#[derive(Clone, Deserialize)]
pub(crate) struct InPersonPlayer {
    pub(crate) user: User,
}

impl InPersonPlayer {
    async fn matches(&self, transaction: &mut Transaction<'_, Postgres>, entrant: &Entrant) -> Result<bool, cal::Error> {
        Ok(match entrant {
            Entrant::MidosHouseTeam(team) => if let Ok(member) = team.members(transaction).await?.into_iter().exactly_one()
                && let Some(ref discord) = member.discord
            {
                discord.id == self.user.discord_id
            } else {
                false
            },
            Entrant::MidosHouseTeamMember { member, .. } => if let Some(ref discord) = member.discord {
                discord.id == self.user.discord_id
            } else {
                false
            },
            Entrant::Discord { id, .. } => *id == self.user.discord_id,
            Entrant::Named { .. } => false,
        })
    }
}

#[derive(Clone, Deserialize)]
pub(crate) struct User {
    pub(crate) discord_id: UserId,
}

type InPersonSchedule = Vec<InPersonMatch>;

#[derive(Debug, thiserror::Error, IsNetworkError)]
pub(crate) enum InPersonScheduleError {
    #[error(transparent)] Reqwest(#[from] reqwest::Error),
    #[error(transparent)] ResponseJson(#[from] wheel::traits::ResponseJsonError),
    #[error(transparent)] ResponseStatus(#[from] wheel::traits::ResponseStatusError),
}

pub(crate) async fn in_person_schedule(global: &GlobalState, tournament_id: i64) -> Result<InPersonSchedule, InPersonScheduleError> {
    lock!(cache = IN_PERSON_CACHE; {
        let (ref mut next_request, ref mut cache) = *cache;
        if *next_request <= Instant::now() {
            *cache = global.http_client.get("https://onsite.speedgaming.org/api/matches")
                .bearer_auth(&global.config.wizzrobe_api_key)
                .query(&[("tournament_id", tournament_id), ("limit", 500)]) //TODO handle pagination if there are more than 500 matches (seems to be undocumented/missing)
                .send().await?
                .detailed_error_for_status().await?
                .json_with_text_in_error().await?;
            *next_request = Instant::now() + IN_PERSON_RATE_LIMIT;
        }
        Ok(cache.clone())
    })
}

pub(crate) async fn info(transaction: &mut Transaction<'_, Postgres>, data: &Data<'_>) -> Result<Option<RawHtml<String>>, InfoError> {
    Ok(match &*data.event {
        "2023onl" => {
            Some(html! {
                article {
                    p {
                        : "Welcome to the 2023 SpeedGaming Live online OoTR tournament, organized by ";
                        : English.join_html_opt(data.organizers(&mut *transaction).await?);
                        : ".";
                        h2 : "See also";
                        ul {
                            li {
                                a(href = "https://docs.google.com/document/d/1EACqBl8ZOreD6xT5jQ2HrdLOnpBpKyjS3FUYK8XFeqg/edit") : "Rules document";
                            }
                            li {
                                a(href = "https://sglive.speedgaming.org/") : "Main SGL event page";
                            }
                            li {
                                a(href = "https://discord.gg/YGzQsUp") : "Main SGL Discord";
                            }
                            li {
                                a(href = uri!(event::info(Series::SpeedGaming, "2023live"))) : "In-person event";
                            }
                        }
                    }
                }
            })
        }
        "2023live" => {
            Some(html! {
                article {
                    p {
                        : "Welcome to the 2023 SpeedGaming Live in-person OoTR tournament, organized by ";
                        : English.join_html_opt(data.organizers(&mut *transaction).await?);
                        : ".";
                        h2 : "See also";
                        ul {
                            li {
                                a(href = "https://docs.google.com/document/d/1EACqBl8ZOreD6xT5jQ2HrdLOnpBpKyjS3FUYK8XFeqg/edit") : "Rules document";
                            }
                            li {
                                a(href = "https://sglive.speedgaming.org/") : "Main SGL event page";
                            }
                            li {
                                a(href = "https://matcherino.com/t/sglive23") : "Matcherino";
                            }
                            li {
                                a(href = "https://discord.gg/YGzQsUp") : "Main SGL Discord";
                            }
                            li {
                                a(href = uri!(event::info(Series::SpeedGaming, "2023onl"))) : "Online event";
                            }
                        }
                    }
                }
            })
        }
        "2024onl" => {
            Some(html! {
                article {
                    p {
                        : "Welcome to the 2024 SpeedGaming Live online OoTR tournament, organized by ";
                        : English.join_html_opt(data.organizers(&mut *transaction).await?);
                        : ".";
                        h2 : "See also";
                        ul {
                            li {
                                a(href = "https://docs.google.com/document/d/1I0IcnGMqKr3QaCgg923SR_SxVu0iytIA_lOhN2ybj9w/edit") : "Rules document";
                            }
                            li {
                                a(href = "https://sglive.speedgaming.org/") : "Main SGL event page";
                            }
                            li {
                                a(href = "https://discord.gg/YGzQsUp") : "Main SGL Discord";
                            }
                            li {
                                a(href = uri!(event::info(Series::SpeedGaming, "2024live"))) : "In-person event";
                            }
                        }
                    }
                }
            })
        }
        "2024live" => {
            Some(html! {
                article {
                    p {
                        : "Welcome to the 2024 SpeedGaming Live in-person OoTR tournament, organized by ";
                        : English.join_html_opt(data.organizers(&mut *transaction).await?);
                        : ".";
                        h2 : "See also";
                        ul {
                            li {
                                a(href = "https://docs.google.com/document/d/1I0IcnGMqKr3QaCgg923SR_SxVu0iytIA_lOhN2ybj9w/edit") : "Rules document";
                            }
                            li {
                                a(href = "https://sglive.speedgaming.org/") : "Main SGL event page";
                            }
                            li {
                                a(href = "https://matcherino.com/t/sglive24") : "Matcherino";
                            }
                            li {
                                a(href = "https://discord.gg/YGzQsUp") : "Main SGL Discord";
                            }
                            li {
                                a(href = uri!(event::info(Series::SpeedGaming, "2024onl"))) : "Online event";
                            }
                        }
                    }
                }
            })
        }
        "2025onl" => {
            Some(html! {
                article {
                    p {
                        : "Welcome to the 2025 SpeedGaming Live online OoTR tournament, organized by ";
                        : English.join_html_opt(data.organizers(&mut *transaction).await?);
                        : ".";
                        h2 : "See also";
                        ul {
                            li {
                                a(href = "https://docs.google.com/document/d/1SFmkuknmCqfO9EmTwMVKmKdema5OQ1InUlbuy16zsy8/edit") : "Rules document";
                            }
                            li {
                                a(href = "https://sglive.speedgaming.org/") : "Main SGL event page";
                            }
                            li {
                                a(href = "https://discord.gg/YGzQsUp") : "Main SGL Discord";
                            }
                            li {
                                a(href = uri!(event::info(Series::SpeedGaming, "2025live"))) : "In-person event";
                            }
                        }
                    }
                }
            })
        }
        "2025live" => {
            Some(html! {
                article {
                    p {
                        : "Welcome to the 2025 SpeedGaming Live in-person OoTR tournament, organized by ";
                        : English.join_html_opt(data.organizers(&mut *transaction).await?);
                        : ".";
                        h2 : "See also";
                        ul {
                            li {
                                a(href = "https://docs.google.com/document/d/1SFmkuknmCqfO9EmTwMVKmKdema5OQ1InUlbuy16zsy8/edit") : "Rules document";
                            }
                            li {
                                a(href = "https://sglive.speedgaming.org/") : "Main SGL event page";
                            }
                            li {
                                a(href = "https://matcherino.com/t/sglive25") : "Matcherino";
                            }
                            li {
                                a(href = "https://discord.gg/YGzQsUp") : "Main SGL Discord";
                            }
                            li {
                                a(href = uri!(event::info(Series::SpeedGaming, "2025onl"))) : "Online event";
                            }
                        }
                    }
                }
            })
        }
        "2026ss" => {
            Some(html! {
                article {
                    p {
                        : "Welcome to the SpeedGaming Summer Series 2026 OoTR tournament, organized by ";
                        : English.join_html_opt(data.organizers(&mut *transaction).await?);
                        : ".";
                        h2 : "See also";
                        ul {
                            li {
                                a(href = "https://docs.google.com/document/d/16jSJ3h7KLMApNLpxxr-eYPzaugZkcFyiGRfcditmxwA/edit") : "Rules document";
                            }
                            li {
                                a(href = "https://summer.speedgaming.org/") : "Main SG event page";
                            }
                            li {
                                a(href = "https://discord.gg/YGzQsUp") : "Main SGL Discord";
                            }
                        }
                    }
                }
            })
        }
        _ => None,
    })
}

pub(crate) fn settings_2023() -> seed::Settings {
    collect![
        format!("user_message") => json!("SGL 2023"),
        format!("open_forest") => json!("closed_deku"),
        format!("open_kakariko") => json!("open"),
        format!("open_door_of_time") => json!(true),
        format!("gerudo_fortress") => json!("fast"),
        format!("bridge") => json!("stones"),
        format!("trials") => json!(0),
        format!("starting_age") => json!("adult"),
        format!("empty_dungeons_mode") => json!("rewards"),
        format!("empty_dungeons_rewards") => json!([
            "Light Medallion",
        ]),
        format!("spawn_positions") => json!([
            "child",
        ]),
        format!("free_bombchu_drops") => json!(false),
        format!("shuffle_mapcompass") => json!("startwith"),
        format!("shuffle_ganon_bosskey") => json!("on_lacs"),
        format!("enhance_map_compass") => json!(true),
        format!("disabled_locations") => json!([
            "Deku Theater Mask of Truth",
            "Kak 40 Gold Skulltula Reward",
            "Kak 50 Gold Skulltula Reward",
        ]),
        format!("allowed_tricks") => json!([
            "logic_fewer_tunic_requirements",
            "logic_grottos_without_agony",
            "logic_child_deadhand",
            "logic_man_on_roof",
            "logic_dc_jump",
            "logic_rusted_switches",
            "logic_windmill_poh",
            "logic_crater_bean_poh_with_hovers",
            "logic_forest_vines",
            "logic_lens_botw",
            "logic_lens_castle",
            "logic_lens_gtg",
            "logic_lens_shadow",
            "logic_lens_shadow_platform",
            "logic_lens_bongo",
            "logic_lens_spirit",
        ]),
        format!("starting_equipment") => json!([
            "deku_shield",
        ]),
        format!("starting_inventory") => json!([
            "ocarina",
            "zeldas_letter",
            "farores_wind",
        ]),
        format!("starting_songs") => json!([
            "prelude",
        ]),
        format!("start_with_consumables") => json!(true),
        format!("no_escape_sequence") => json!(true),
        format!("no_guard_stealth") => json!(true),
        format!("no_epona_race") => json!(true),
        format!("skip_some_minigame_phases") => json!(true),
        format!("free_scarecrow") => json!(true),
        format!("fast_bunny_hood") => json!(true),
        format!("chicken_count") => json!(3),
        format!("big_poe_count") => json!(1),
        format!("correct_chest_appearances") => json!("both"),
        format!("minor_items_as_major_chest") => json!("bombchus"),
        format!("correct_potcrate_appearances") => json!("textures_content"),
        format!("hint_dist") => json!("sgl2023"),
        format!("misc_hints") => json!([
            "altar",
            "ganondorf",
            "warp_songs",
            "20_skulltulas",
            "30_skulltulas",
        ]),
        format!("junk_ice_traps") => json!("off"),
        format!("ice_trap_appearance") => json!("junk_only"),
        format!("adult_trade_start") => json!([
            "Prescription",
            "Eyeball Frog",
            "Eyedrops",
            "Claim Check",
        ]),
    ]
}

pub(crate) fn settings_2024() -> seed::Settings {
    collect![
        format!("user_message") => json!("SGL 2024 (Experimental)"),
        format!("open_forest") => json!("closed_deku"),
        format!("open_kakariko") => json!("open"),
        format!("open_door_of_time") => json!(true),
        format!("gerudo_fortress") => json!("fast"),
        format!("bridge") => json!("stones"),
        format!("trials") => json!(0),
        format!("starting_age") => json!("adult"),
        format!("empty_dungeons_mode") => json!("rewards"),
        format!("empty_dungeons_rewards") => json!([
            "Light Medallion",
        ]),
        format!("spawn_positions") => json!([
            "child",
        ]),
        format!("free_bombchu_drops") => json!(false),
        format!("shuffle_mapcompass") => json!("startwith"),
        format!("shuffle_ganon_bosskey") => json!("on_lacs"),
        format!("enhance_map_compass") => json!(true),
        format!("disabled_locations") => json!([
            "Deku Theater Mask of Truth",
            "Kak 40 Gold Skulltula Reward",
            "Kak 50 Gold Skulltula Reward",
        ]),
        format!("allowed_tricks") => json!([
            "logic_fewer_tunic_requirements",
            "logic_grottos_without_agony",
            "logic_child_deadhand",
            "logic_man_on_roof",
            "logic_dc_jump",
            "logic_rusted_switches",
            "logic_windmill_poh",
            "logic_crater_bean_poh_with_hovers",
            "logic_forest_vines",
            "logic_lens_botw",
            "logic_lens_castle",
            "logic_lens_gtg",
            "logic_lens_shadow",
            "logic_lens_shadow_platform",
            "logic_lens_bongo",
            "logic_lens_spirit",
            "logic_deku_b1_skip",
        ]),
        format!("starting_equipment") => json!([
            "deku_shield",
        ]),
        format!("starting_inventory") => json!([
            "ocarina",
            "zeldas_letter",
            "lens",
            "farores_wind",
        ]),
        format!("starting_songs") => json!([
            "prelude",
        ]),
        format!("start_with_consumables") => json!(true),
        format!("skip_reward_from_rauru") => json!(true),
        format!("no_escape_sequence") => json!(true),
        format!("no_guard_stealth") => json!(true),
        format!("no_epona_race") => json!(true),
        format!("skip_some_minigame_phases") => json!(true),
        format!("free_scarecrow") => json!(true),
        format!("fast_bunny_hood") => json!(true),
        format!("chicken_count") => json!(3),
        format!("big_poe_count") => json!(1),
        format!("ruto_already_f1_jabu") => json!(true),
        format!("correct_chest_appearances") => json!("both"),
        format!("minor_items_as_major_chest") => json!([
            "bombchus",
        ]),
        format!("hint_dist") => json!("sgl2024"),
        format!("misc_hints") => json!([
            "altar",
            "ganondorf",
            "warp_songs",
            "20_skulltulas",
            "30_skulltulas",
        ]),
        format!("blue_fire_arrows") => json!(true),
        format!("junk_ice_traps") => json!("off"),
        format!("ice_trap_appearance") => json!("junk_only"),
        format!("adult_trade_start") => json!([
            "Claim Check",
        ]),
    ]
}

pub(crate) fn settings_2025() -> seed::Settings {
    collect![
        format!("user_message") => json!("SGL 2025 Tournament"),
        format!("password_lock") => json!(true),
        format!("triforce_count_per_world") => json!(28),
        format!("triforce_goal_per_world") => json!(24),
        format!("bridge") => json!("stones"),
        format!("bridge_rewards") => json!(7),
        format!("trials") => json!(0),
        format!("shuffle_ganon_bosskey") => json!("on_lacs"),
        format!("open_forest") => json!("closed_deku"),
        format!("open_kakariko") => json!("open"),
        format!("open_door_of_time") => json!(true),
        format!("gerudo_fortress") => json!("fast"),
        format!("starting_age") => json!("adult"),
        format!("empty_dungeons_mode") => json!("rewards"),
        format!("empty_dungeons_rewards") => json!([
            "Light Medallion",
        ]),
        format!("spawn_positions") => json!([
            "child",
        ]),
        format!("free_bombchu_drops") => json!(false),
        format!("adult_trade_start") => json!([
            "Claim Check",
        ]),
        format!("shuffle_mapcompass") => json!("startwith"),
        format!("enhance_map_compass") => json!(true),
        format!("disabled_locations") => json!([
            "Deku Theater Mask of Truth",
            "Kak 40 Gold Skulltula Reward",
            "Kak 50 Gold Skulltula Reward",
            "Sheik at Temple",
        ]),
        format!("allowed_tricks") => json!([
            "logic_fewer_tunic_requirements",
            "logic_grottos_without_agony",
            "logic_child_deadhand",
            "logic_man_on_roof",
            "logic_dc_jump",
            "logic_rusted_switches",
            "logic_windmill_poh",
            "logic_crater_bean_poh_with_hovers",
            "logic_forest_vines",
            "logic_lens_botw",
            "logic_lens_castle",
            "logic_lens_gtg",
            "logic_lens_shadow",
            "logic_lens_shadow_platform",
            "logic_lens_bongo",
            "logic_lens_spirit",
            "logic_visible_collisions",
            "logic_deku_b1_skip",
        ]),
        format!("starting_equipment") => json!([
            "deku_shield",
        ]),
        format!("starting_inventory") => json!([
            "ocarina",
            "farores_wind",
            "lens",
            "zeldas_letter",
        ]),
        format!("starting_songs") => json!([
            "prelude",
        ]),
        format!("start_with_consumables") => json!(true),
        format!("skip_reward_from_rauru") => json!(true),
        format!("no_escape_sequence") => json!(true),
        format!("no_guard_stealth") => json!(true),
        format!("no_epona_race") => json!(true),
        format!("skip_some_minigame_phases") => json!(true),
        format!("free_scarecrow") => json!(true),
        format!("fast_bunny_hood") => json!(true),
        format!("ruto_already_f1_jabu") => json!(true),
        format!("fast_shadow_boat") => json!(true),
        format!("chicken_count") => json!(3),
        format!("big_poe_count") => json!(1),
        format!("hint_dist_user") => json!({
            "name":                  "sgl2025",
            "gui_name":              "SGL 2025",
            "description":           "Hint distribution used for SGL 2025.",
            "add_locations":         [
                { "location": "Deku Theater Skull Mask", "types": ["always"] },
            ],
            "remove_locations":      [
                { "location": "Sheik in Crater", "types": ["sometimes"] },
                { "location": "Song from Royal Familys Tomb", "types": ["sometimes"] },
                { "location": "Sheik in Forest", "types": ["sometimes"] },
                { "location": "Sheik at Temple", "types": ["sometimes"] },
                { "location": "Sheik at Colossus", "types": ["sometimes"] },
                { "location": "LH Sun", "types": ["sometimes"] },
                { "location": "GF HBA 1500 Points", "types": ["sometimes"] },
                { "location": "GC Maze Left Chest", "types": ["sometimes"] },
                { "location": "GV Chest", "types": ["sometimes"] },
                { "location": "Graveyard Royal Familys Tomb Chest", "types": ["sometimes"] },
                { "location": "GC Pot Freestanding PoH", "types": ["sometimes"] },
                { "location": "LH Lab Dive", "types": ["sometimes"] },
                { "location": "Fire Temple Megaton Hammer Chest", "types": ["sometimes"] },
                { "location": "Water Temple Boss Key Chest", "types": ["sometimes"] },
                { "location": "Gerudo Training Ground Maze Path Final Chest", "types": ["sometimes"] },
                { "location": "Spirit Temple Silver Gauntlets Chest", "types": ["sometimes"] },
                { "location": "Spirit Temple Mirror Shield Chest", "types": ["sometimes"] },
                { "location": "Shadow Temple Freestanding Key", "types": ["sometimes"] },
                { "location": "Ice Cavern Iron Boots Chest", "types": ["sometimes"] },
                { "location": "DMT Biggoron", "types": ["sometimes"] },
                { "location": "Graveyard Dampe Race Rewards", "types": ["dual"] },
                { "location": "Graveyard Royal Family Tomb Contents", "types": ["dual"] },
                { "location": "Ice Cavern Final Room", "types": ["dual"] },
                { "location": "Fire Temple Lower Loop", "types": ["dual"] },
                { "location": "Spirit Temple Colossus Hands", "types": ["dual"] },
                { "location": "Spirit Temple Adult Lower", "types": ["dual"] },
                { "location": "Shadow Temple Invisible Blades Chests", "types": ["dual"] },
                { "location": "Shadow Temple Spike Walls Room", "types": ["dual"] },
                { "location": "Ganons Castle Spirit Trial Chests", "types": ["dual"] },
            ],
            "add_items":             [],
            "remove_items":          [
                { "item": "Zeldas Lullaby", "types": ["woth", "goal"] },
            ],
            "excluded_goal_categories": ["ganon"],
            "dungeons_woth_limit":   2,
            "dungeons_barren_limit": 1,
            "one_hint_per_goal":     true,
            "named_items_required":  true,
            "vague_named_items":     false,
            "distribution":          {
                "trial":           {"order": 1, "weight": 0.0, "fixed":   0, "copies": 2},
                "entrance_always": {"order": 2, "weight": 0.0, "fixed":   0, "copies": 2},
                "always":          {"order": 3, "weight": 0.0, "fixed":   0, "copies": 2, "remove_stones": [
                    "ToT (Left)",
                    "ToT (Left-Center)",
                    "ToT (Right-Center)",
                    "ToT (Right)",
                    "HF (Cow Grotto)",
                    "HC (Storms Grotto)",
                ]},
                "junk":            {"order": 4, "weight": 0.0, "fixed":   2, "copies": 1, "priority_stones": [
                    "HF (Cow Grotto)",
                    "HC (Storms Grotto)",
                ]},
                "barren":          {"order": 5, "weight": 0.0, "fixed":   4, "copies": 1, "priority_stones": [
                    "ToT (Left)",
                    "ToT (Left-Center)",
                    "ToT (Right-Center)",
                    "ToT (Right)",
                ]},
                "goal":            {"order": 6, "weight": 0.0, "fixed":   5, "copies": 2},
                "dual":            {"order": 7, "weight": 0.0, "fixed":   3, "copies": 2},
                "sometimes":       {"order": 8, "weight": 0.0, "fixed": 100, "copies": 2},
                "woth":            {"order": 0, "weight": 0.0, "fixed":   0, "copies": 2},
                "entrance":        {"order": 0, "weight": 0.0, "fixed":   0, "copies": 2},
                "random":          {"order": 0, "weight": 0.0, "fixed":   0, "copies": 2},
                "item":            {"order": 0, "weight": 0.0, "fixed":   0, "copies": 2},
                "song":            {"order": 0, "weight": 0.0, "fixed":   0, "copies": 2},
                "overworld":       {"order": 0, "weight": 0.0, "fixed":   0, "copies": 2},
                "dungeon":         {"order": 0, "weight": 0.0, "fixed":   0, "copies": 2},
                "named-item":      {"order": 0, "weight": 0.0, "fixed":   0, "copies": 2},
            },
        }),
        format!("plandomized_locations") => json!({
            "ToT Reward from Rauru": "Forest Medallion",
        }),
        format!("misc_hints") => json!([
            "altar",
            "ganondorf",
            "warp_songs_and_owls",
            "20_skulltulas",
            "30_skulltulas",
        ]),
        format!("correct_chest_appearances") => json!("both"),
        format!("minor_items_as_major_chest") => json!([
            "bombchus",
        ]),
        format!("correct_potcrate_appearances") => json!("off"),
        format!("key_appearance_match_dungeon") => json!(true),
        format!("blue_fire_arrows") => json!(true),
        format!("tcg_requires_lens") => json!(true),
        format!("junk_ice_traps") => json!("off"),
        format!("ice_trap_appearance") => json!("junk_only"),
    ]
}

pub(crate) fn settings_2026(alr: bool) -> seed::Settings {
    collect![
        format!("user_message") => json!("SGL 2026 Tournament"),
        format!("password_lock") => json!(true),
        format!("reachable_locations") => json!(if alr { "all" } else { "beatable" }),
        format!("triforce_count_per_world") => json!(28),
        format!("triforce_goal_per_world") => json!(24),
        format!("bridge") => json!("stones"),
        format!("bridge_rewards") => json!(7),
        format!("trials") => json!(0),
        format!("shuffle_ganon_bosskey") => json!("on_lacs"),
        format!("open_forest") => json!("closed_deku"),
        format!("open_kakariko") => json!("open"),
        format!("open_door_of_time") => json!("open"),
        format!("gerudo_fortress") => json!("fast"),
        format!("starting_age") => json!("adult"),
        format!("empty_dungeons_mode") => json!("rewards"),
        format!("empty_dungeons_rewards") => json!([
            "Light Medallion",
        ]),
        format!("spawn_positions") => json!([
            "child",
        ]),
        format!("free_bombchu_drops") => json!(false),
        format!("adult_trade_start") => json!([
            "Claim Check",
        ]),
        format!("shuffle_mapcompass") => json!("startwith"),
        format!("enhance_map_compass") => json!([
            "map_mq",
            "compass_reward",
        ]),
        format!("disabled_locations") => json!([
            "Deku Theater Mask of Truth",
            "Kak 40 Gold Skulltula Reward",
            "Kak 50 Gold Skulltula Reward",
            "Sheik at Temple",
        ]),
        format!("allowed_tricks") => json!([
            "logic_fewer_tunic_requirements",
            "logic_grottos_without_agony",
            "logic_child_deadhand",
            "logic_man_on_roof",
            "logic_dc_jump",
            "logic_rusted_switches",
            "logic_windmill_poh",
            "logic_crater_bean_poh_with_hovers",
            "logic_forest_vines",
            "logic_lens_botw",
            "logic_lens_castle",
            "logic_lens_gtg",
            "logic_lens_shadow",
            "logic_lens_shadow_platform",
            "logic_lens_bongo",
            "logic_lens_spirit",
            "logic_visible_collisions",
            "logic_deku_b1_skip",
        ]),
        format!("starting_equipment") => json!([
            "deku_shield",
        ]),
        format!("starting_inventory") => json!([
            "ocarina",
            "farores_wind",
            "lens",
            "zeldas_letter",
        ]),
        format!("starting_songs") => json!([
            "prelude",
        ]),
        format!("start_with_consumables") => json!(true),
        format!("skip_reward_from_rauru") => json!(true),
        format!("no_escape_sequence") => json!(true),
        format!("no_guard_stealth") => json!(true),
        format!("no_epona_race") => json!(true),
        format!("skip_some_minigame_phases") => json!(true),
        format!("scarecrow_behavior") => json!("free"),
        format!("fast_bunny_hood") => json!(true),
        format!("ruto_already_f1_jabu") => json!(true),
        format!("fast_shadow_boat") => json!(true),
        format!("chicken_count") => json!(3),
        format!("big_poe_count") => json!(1),
        format!("hint_dist_user") => json!({
            "name":                  "sgl",
            "gui_name":              "SGL 2026",
            "description":           "Hint distribution used for SGL 2026.",
            "add_locations":         [
                { "location": "Deku Theater Skull Mask", "types": ["always"] },
            ],
            "remove_locations":      [
                { "location": "Sheik in Crater", "types": ["sometimes"] },
                { "location": "Song from Royal Familys Tomb", "types": ["sometimes"] },
                { "location": "Sheik in Forest", "types": ["sometimes"] },
                { "location": "Sheik at Temple", "types": ["sometimes"] },
                { "location": "Sheik at Colossus", "types": ["sometimes"] },
                { "location": "LH Sun", "types": ["sometimes"] },
                { "location": "GF HBA 1500 Points", "types": ["sometimes"] },
                { "location": "GC Maze Left Chest", "types": ["sometimes"] },
                { "location": "GV Chest", "types": ["sometimes"] },
                { "location": "Graveyard Royal Familys Tomb Chest", "types": ["sometimes"] },
                { "location": "GC Pot Freestanding PoH", "types": ["sometimes"] },
                { "location": "LH Lab Dive", "types": ["sometimes"] },
                { "location": "Fire Temple Megaton Hammer Chest", "types": ["sometimes"] },
                { "location": "Water Temple Boss Key Chest", "types": ["sometimes"] },
                { "location": "Gerudo Training Ground Maze Path Final Chest", "types": ["sometimes"] },
                { "location": "Spirit Temple Silver Gauntlets Chest", "types": ["sometimes"] },
                { "location": "Spirit Temple Mirror Shield Chest", "types": ["sometimes"] },
                { "location": "Shadow Temple Freestanding Key", "types": ["sometimes"] },
                { "location": "Ice Cavern Iron Boots Chest", "types": ["sometimes"] },
                { "location": "DMT Biggoron", "types": ["sometimes"] },
                { "location": "Graveyard Dampe Race Rewards", "types": ["dual"] },
                { "location": "Graveyard Royal Family Tomb Contents", "types": ["dual"] },
                { "location": "Ice Cavern Final Room", "types": ["dual"] },
                { "location": "Fire Temple Lower Loop", "types": ["dual"] },
                { "location": "Spirit Temple Colossus Hands", "types": ["dual"] },
                { "location": "Spirit Temple Adult Lower", "types": ["dual"] },
                { "location": "Shadow Temple Invisible Blades Chests", "types": ["dual"] },
                { "location": "Shadow Temple Spike Walls Room", "types": ["dual"] },
                { "location": "Ganons Castle Spirit Trial Chests", "types": ["dual"] },
            ],
            "add_items":             [],
            "remove_items":          [
                { "item": "Zeldas Lullaby", "types": ["woth", "goal"] },
            ],
            "excluded_goal_categories": [],
            "dungeons_woth_limit":   2,
            "dungeons_barren_limit": 1,
            "one_hint_per_goal":     true,
            "named_items_required":  true,
            "vague_named_items":     false,
            "distribution":          {
                "trial":           {"order": 1, "weight": 0.0, "fixed":   0, "copies": 2},
                "entrance_always": {"order": 2, "weight": 0.0, "fixed":   0, "copies": 2},
                "always":          {"order": 3, "weight": 0.0, "fixed":   0, "copies": 2, "remove_stones": [
                    "ToT (Left)",
                    "ToT (Left-Center)",
                    "ToT (Right-Center)",
                    "ToT (Right)",
                    "HF (Cow Grotto)",
                    "HC (Storms Grotto)",
                ]},
                "junk":            {"order": 4, "weight": 0.0, "fixed":   2, "copies": 1, "priority_stones": [
                    "HF (Cow Grotto)",
                    "HC (Storms Grotto)",
                ]},
                "barren":          {"order": 5, "weight": 0.0, "fixed":   4, "copies": 1, "priority_stones": [
                    "ToT (Left)",
                    "ToT (Left-Center)",
                    "ToT (Right-Center)",
                    "ToT (Right)",
                ]},
                "goal":            {"order": 6, "weight": 0.0, "fixed":   5, "copies": 2},
                "dual":            {"order": 7, "weight": 0.0, "fixed":   3, "copies": 2},
                "sometimes":       {"order": 8, "weight": 0.0, "fixed": 100, "copies": 2},
                "woth":            {"order": 0, "weight": 0.0, "fixed":   0, "copies": 2},
                "entrance":        {"order": 0, "weight": 0.0, "fixed":   0, "copies": 2},
                "random":          {"order": 0, "weight": 0.0, "fixed":   0, "copies": 2},
                "item":            {"order": 0, "weight": 0.0, "fixed":   0, "copies": 2},
                "song":            {"order": 0, "weight": 0.0, "fixed":   0, "copies": 2},
                "overworld":       {"order": 0, "weight": 0.0, "fixed":   0, "copies": 2},
                "dungeon":         {"order": 0, "weight": 0.0, "fixed":   0, "copies": 2},
                "named-item":      {"order": 0, "weight": 0.0, "fixed":   0, "copies": 2},
            },
        }),
        format!("plandomized_locations") => json!({
            "ToT Reward from Rauru": "Forest Medallion",
        }),
        format!("misc_hints") => json!([
            "altar",
            "ganondorf",
            "warp_songs_and_owls",
            "20_skulltulas",
            "30_skulltulas",
        ]),
        format!("correct_chest_appearances") => json!("both"),
        format!("minor_items_as_major_chest") => json!([
            "bombchus",
        ]),
        format!("correct_potcrate_appearances") => json!("off"),
        format!("key_appearance_match_dungeon") => json!(true),
        format!("blue_fire_arrows") => json!(true),
        format!("tcg_requires_lens") => json!(true),
        format!("junk_ice_traps") => json!("off"),
        format!("ice_trap_appearance") => json!("junk_only"),
    ]
}
