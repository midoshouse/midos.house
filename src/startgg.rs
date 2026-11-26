use {
    graphql_client::GraphQLQuery,
    typemap_rev::TypeMap,
    crate::prelude::*,
};

/// From https://dev.start.gg/docs/rate-limits:
///
/// > You may not average more than 80 requests per 60 seconds.
const RATE_LIMIT: Duration = Duration::from_millis(60_000 / 80);

static CACHE: LazyLock<Mutex<(Instant, TypeMap)>> = LazyLock::new(|| Mutex::new((Instant::now() + RATE_LIMIT, TypeMap::default())));

struct QueryCache<T: GraphQLQuery> {
    _phantom: PhantomData<T>,
}

impl<T: GraphQLQuery + 'static> TypeMapKey for QueryCache<T>
where T::Variables: Send + Sync, T::ResponseData: Send + Sync {
    type Value = HashMap<T::Variables, (Instant, T::ResponseData)>;
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error(transparent)] Reqwest(#[from] reqwest::Error),
    #[error(transparent)] ResponseJson(#[from] wheel::traits::ResponseJsonError),
    #[error(transparent)] ResponseStatus(#[from] wheel::traits::ResponseStatusError),
    #[error("{} GraphQL errors", .0.len())]
    GraphQL(Vec<graphql_client::Error>),
    #[error("GraphQL response returned neither `data` nor `errors`")]
    NoDataNoErrors,
    #[error("no match on query, got {0:?}")]
    NoQueryMatch(event_sets_query::ResponseData),
}

impl IsNetworkError for Error {
    fn is_network_error(&self) -> bool {
        match self {
            Self::Reqwest(e) => e.is_network_error(),
            Self::ResponseJson(e) => e.is_network_error(),
            Self::ResponseStatus(e) => e.is_network_error(),
            Self::GraphQL(errors) => errors.iter().all(|graphql_client::Error { message, .. }| message == "An unknown error has occurred"),
            Self::NoDataNoErrors | Self::NoQueryMatch(_) => false,
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum IdInner {
    Number(serde_json::Number),
    String(String),
}

impl From<IdInner> for ID {
    fn from(inner: IdInner) -> Self {
        Self(match inner {
            IdInner::Number(n) => n.to_string(),
            IdInner::String(s) => s,
        })
    }
}

/// Workaround for <https://github.com/smashgg/developer-portal/issues/171>
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize, sqlx::Type)]
#[serde(from = "IdInner", into = "String")]
#[sqlx(transparent)]
pub struct ID(pub(crate) String);

impl fmt::Display for ID {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl From<ID> for String {
    fn from(ID(s): ID) -> Self {
        s
    }
}

type Int = i64;
type String = std::string::String;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "assets/graphql/startgg-schema.json",
    query_path = "assets/graphql/startgg-current-user-query.graphql",
    skip_default_scalars, // workaround for https://github.com/smashgg/developer-portal/issues/171
    variables_derives = "Clone, PartialEq, Eq, Hash",
    response_derives = "Debug, Clone",
)]
pub(crate) struct CurrentUserQuery;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "assets/graphql/startgg-schema.json",
    query_path = "assets/graphql/startgg-event-sets-query.graphql",
    skip_default_scalars, // workaround for https://github.com/smashgg/developer-portal/issues/171
    variables_derives = "Clone, PartialEq, Eq, Hash",
    response_derives = "Debug, Clone",
)]
pub(crate) struct EventSetsQuery;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "assets/graphql/startgg-schema.json",
    query_path = "assets/graphql/startgg-report-multi-game-result-mutation.graphql",
    skip_default_scalars, // workaround for https://github.com/smashgg/developer-portal/issues/171
    variables_derives = "Clone, PartialEq, Eq, Hash",
    response_derives = "Debug, Clone",
)]
pub(crate) struct ReportMultiGameResultMutation;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "assets/graphql/startgg-schema.json",
    query_path = "assets/graphql/startgg-report-one-game-result-mutation.graphql",
    skip_default_scalars, // workaround for https://github.com/smashgg/developer-portal/issues/171
    variables_derives = "Clone, PartialEq, Eq, Hash",
    response_derives = "Debug, Clone",
)]
pub(crate) struct ReportOneGameResultMutation;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "assets/graphql/startgg-schema.json",
    query_path = "assets/graphql/startgg-set-scores-query.graphql",
    skip_default_scalars, // workaround for https://github.com/smashgg/developer-portal/issues/171
    variables_derives = "Clone, PartialEq, Eq, Hash",
    response_derives = "Debug, Clone",
)]
pub(crate) struct SetScoresQuery;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "assets/graphql/startgg-schema.json",
    query_path = "assets/graphql/startgg-team-members-query.graphql",
    skip_default_scalars, // workaround for https://github.com/smashgg/developer-portal/issues/171
    variables_derives = "Clone, PartialEq, Eq, Hash",
    response_derives = "Debug, Clone",
)]
pub(crate) struct TeamMembersQuery;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "assets/graphql/startgg-schema.json",
    query_path = "assets/graphql/startgg-user-slug-query.graphql",
    skip_default_scalars, // workaround for https://github.com/smashgg/developer-portal/issues/171
    variables_derives = "Clone, PartialEq, Eq, Hash",
    response_derives = "Debug, Clone",
)]
pub(crate) struct UserSlugQuery;

async fn query_inner<T: GraphQLQuery + 'static>(http_client: &reqwest::Client, auth_token: &str, variables: T::Variables, next_request: &mut Instant) -> Result<T::ResponseData, Error>
where T::Variables: Clone + Eq + Hash + Send + Sync, T::ResponseData: Clone + Send + Sync {
    sleep_until(*next_request).await;
    let graphql_client::Response { data, errors, extensions: _ } = http_client.post("https://api.start.gg/gql/alpha")
        .bearer_auth(auth_token)
        .json(&T::build_query(variables))
        .send().await?
        .detailed_error_for_status().await?
        .json_with_text_in_error::<graphql_client::Response<T::ResponseData>>().await?;
    *next_request = Instant::now() + RATE_LIMIT;
    match (data, errors) {
        (Some(_), Some(errors)) if !errors.is_empty() => Err(Error::GraphQL(errors)),
        (Some(data), _) => Ok(data),
        (None, Some(errors)) => Err(Error::GraphQL(errors)),
        (None, None) => Err(Error::NoDataNoErrors),
    }
}

pub(crate) async fn query_uncached<T: GraphQLQuery + 'static>(http_client: &reqwest::Client, auth_token: &str, variables: T::Variables) -> Result<T::ResponseData, Error>
where T::Variables: Clone + Eq + Hash + Send + Sync, T::ResponseData: Clone + Send + Sync {
    lock!(cache = CACHE; {
        let (ref mut next_request, _) = *cache;
        query_inner::<T>(http_client, auth_token, variables, next_request).await
    })
}

pub(crate) async fn query_cached<T: GraphQLQuery + 'static>(http_client: &reqwest::Client, auth_token: &str, variables: T::Variables) -> Result<T::ResponseData, Error>
where T::Variables: Clone + Eq + Hash + Send + Sync, T::ResponseData: Clone + Send + Sync {
    lock!(cache = CACHE; {
        let (ref mut next_request, ref mut cache) = *cache;
        Ok(match cache.entry::<QueryCache<T>>().or_default().entry(variables.clone()) {
            hash_map::Entry::Occupied(mut entry) => {
                let (retrieved, entry) = entry.get_mut();
                if retrieved.elapsed() >= Duration::from_mins(5) {
                    *entry = query_inner::<T>(http_client, auth_token, variables, next_request).await?;
                    *retrieved = Instant::now();
                }
                entry.clone()
            }
            hash_map::Entry::Vacant(entry) => {
                let data = query_inner::<T>(http_client, auth_token, variables, next_request).await?;
                entry.insert((Instant::now(), data.clone()));
                data
            }
        })
    })
}

pub(crate) enum ImportSkipReason {
    Exists,
    Preview,
    Slots,
    SetGamesType,
}

impl fmt::Display for ImportSkipReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exists => write!(f, "already exists"),
            Self::Preview => write!(f, "is a preview"),
            Self::Slots => write!(f, "no match on slots"),
            Self::SetGamesType => write!(f, "unknown games type"),
        }
    }
}

async fn races_to_import_inner(transaction: &mut Transaction<'_, Postgres>, global: &GlobalState, event: &event::Data<'_>, event_slug: &str) -> Result<(Vec<Race>, Vec<(ID, ImportSkipReason)>), cal::Error> {
    async fn process_set(
        transaction: &mut Transaction<'_, Postgres>,
        http_client: &reqwest::Client,
        event: &event::Data<'_>,
        races: &mut Vec<Race>,
        startgg_event: &str,
        set: ID,
        mut phase: Option<String>,
        mut round: Option<String>,
        pool: Option<String>,
        team1: Team,
        team2: Team,
        set_games_type: Option<i64>,
        total_games: Option<i64>,
        best_of: Option<i64>,
    ) -> Result<Option<ImportSkipReason>, cal::Error> {
        if let Some(row) = sqlx::query!("
            SELECT mapped_phase, mapped_round
            FROM startgg_phase_round_mappings
            WHERE (original_phase IS NULL OR original_phase = $1) AND (original_round IS NULL OR original_round = $2)
            ORDER BY (original_phase IS NOT NULL AND original_round IS NOT NULL) DESC, (original_phase IS NOT NULL OR original_round IS NOT NULL) DESC
            LIMIT 1
        ", &phase as _, &round as _).fetch_optional(&mut **transaction).await? {
            if let Some(mapped_phase) = row.mapped_phase {
                phase = Some(if mapped_phase.contains("{% pool %}") {
                    mapped_phase.replace("{% pool %}", pool.as_deref().ok_or(cal::Error::PoolPlaceholder)?)
                } else {
                    mapped_phase
                });
            }
            if let Some(mapped_round) = row.mapped_round {
                round = Some(if mapped_round.contains("{% pool %}") {
                    mapped_round.replace("{% pool %}", pool.as_deref().ok_or(cal::Error::PoolPlaceholder)?)
                } else {
                    mapped_round
                });
            }
        }
        races.push(Race {
            id: Id::new(&mut *transaction).await?,
            series: event.series,
            event: event.event.to_string(),
            source: cal::Source::StartGG {
                event: startgg_event.to_owned(),
                set,
            },
            entrants: Entrants::Two([
                Entrant::MidosHouseTeam(team1.clone()),
                Entrant::MidosHouseTeam(team2.clone()),
            ]),
            game: match set_games_type {
                Some(1) => best_of.map(|best_of| best_of.try_into().expect("too many games")),
                Some(2) => total_games.map(|total_games| total_games.try_into().expect("too many games")),
                _ => return Ok(Some(ImportSkipReason::SetGamesType)),
            },
            scheduling_thread: None,
            schedule: RaceSchedule::Unscheduled,
            schedule_updated_at: None,
            fpa_invoked: false,
            draft: if let Some(draft_kind) = event.draft_kind() {
                Some(Draft::for_game1(&mut *transaction, http_client, draft_kind, event, phase.as_deref(), [&team1, &team2]).await?)
            } else {
                None
            },
            seed: seed::Data::default(),
            video_urls: HashMap::default(),
            restreamers: HashMap::default(),
            commentators: HashMap::default(),
            trackers: HashMap::default(),
            last_edited_by: None,
            last_edited_at: None,
            ignored: false,
            schedule_locked: false,
            notified: false,
            async_notified1: false,
            async_notified2: false,
            async_notified3: false,
            phase, round,
        });
        Ok(None)
    }

    async fn process_page(transaction: &mut Transaction<'_, Postgres>, global: &GlobalState, event: &event::Data<'_>, event_slug: &str, page: i64, races: &mut Vec<Race>, skips: &mut Vec<(ID, ImportSkipReason)>) -> Result<i64, cal::Error> {
        let response = query_cached::<EventSetsQuery>(&global.http_client, global.config.startgg.as_deref().ok_or(cal::Error::StartGGToken)?, event_sets_query::Variables { event_slug: event_slug.to_owned(), page }).await?;
        let event_sets_query::ResponseData {
            event: Some(event_sets_query::EventSetsQueryEvent {
                sets: Some(event_sets_query::EventSetsQueryEventSets {
                    page_info: Some(event_sets_query::EventSetsQueryEventSetsPageInfo { total_pages: Some(total_pages) }),
                    nodes: Some(sets),
                }),
            }),
        } = response else { return Err(Error::NoQueryMatch(response).into()) };
        for set in sets.into_iter().filter_map(identity) {
            let event_sets_query::EventSetsQueryEventSetsNodes { id: Some(id), phase_group, full_round_text, slots: Some(slots), set_games_type, total_games, round } = set else { panic!("unexpected set format") };
            if id.0.starts_with("preview") {
                skips.push((id, ImportSkipReason::Preview));
            } else if sqlx::query_scalar!(r#"SELECT EXISTS (SELECT 1 FROM races WHERE startgg_set = $1) AS "exists!""#, id as _).fetch_one(&mut **transaction).await? {
                skips.push((id, ImportSkipReason::Exists));
            } else if let [
                Some(event_sets_query::EventSetsQueryEventSetsNodesSlots { entrant: Some(event_sets_query::EventSetsQueryEventSetsNodesSlotsEntrant { id: Some(ref team1) }) }),
                Some(event_sets_query::EventSetsQueryEventSetsNodesSlots { entrant: Some(event_sets_query::EventSetsQueryEventSetsNodesSlotsEntrant { id: Some(ref team2) }) }),
            ] = *slots {
                let team1 = Team::from_startgg(&mut *transaction, team1).await?.ok_or_else(|| cal::Error::UnknownTeamStartGG {
                    mh_series: event.series,
                    mh_event: event.event.to_string(),
                    startgg_event: event_slug.to_owned(),
                    entrant_id: team1.clone(),
                    context: "team 1",
                })?;
                let team2 = Team::from_startgg(&mut *transaction, team2).await?.ok_or_else(|| cal::Error::UnknownTeamStartGG {
                    mh_series: event.series,
                    mh_event: event.event.to_string(),
                    startgg_event: event_slug.to_owned(),
                    entrant_id: team2.clone(),
                    context: "team 2",
                })?;
                let best_of = phase_group.as_ref()
                    .and_then(|event_sets_query::EventSetsQueryEventSetsNodesPhaseGroup { rounds, .. }| rounds.as_ref())
                    .and_then(|rounds| rounds.iter().filter_map(Option::as_ref).find(|event_sets_query::EventSetsQueryEventSetsNodesPhaseGroupRounds { number, .. }| *number == round))
                    .and_then(|event_sets_query::EventSetsQueryEventSetsNodesPhaseGroupRounds { best_of, .. }| *best_of);
                let phase = phase_group.as_ref()
                    .and_then(|event_sets_query::EventSetsQueryEventSetsNodesPhaseGroup { phase, .. }| phase.as_ref())
                    .and_then(|event_sets_query::EventSetsQueryEventSetsNodesPhaseGroupPhase { name }| name.clone());
                let pool = phase_group.and_then(|event_sets_query::EventSetsQueryEventSetsNodesPhaseGroup { display_identifier, .. }| display_identifier);
                if let Some(reason) = process_set(&mut *transaction, &global.http_client, event, races, event_slug, id.clone(), phase, full_round_text, pool, team1, team2, set_games_type, total_games, best_of).await? {
                    skips.push((id, reason));
                }
            } else {
                skips.push((id, ImportSkipReason::Slots));
            }
        }
        Ok(total_pages)
    }

    let mut races = Vec::default();
    let mut skips = Vec::default();
    let total_pages = process_page(&mut *transaction, global, event, event_slug, 1, &mut races, &mut skips).await?;
    for page in 2..=total_pages {
        process_page(&mut *transaction, global, event, event_slug, page, &mut races, &mut skips).await?;
    }
    Ok((races, skips))
}

/// Returns:
///
/// * A list of races to import. Only one race for each match is imported, with the `game` field specifying the total number of games in the match.
///   The caller is expected to duplicate this race to get the different games of the match, and create a single scheduling thread for the match.
///   A `game` value of `None` should be treated like `Some(1)`.
/// * A list of start.gg set IDs that were not imported, along with the reasons they were skipped.
pub(crate) async fn races_to_import<'a>(mut transaction: Transaction<'a, Postgres>, global: &GlobalState, event: &event::Data<'_>, event_slug: &str) -> Result<(Transaction<'a, Postgres>, Vec<Race>, Vec<(ID, ImportSkipReason)>), cal::Error> {
    Ok(loop {
        match races_to_import_inner(&mut transaction, global, &event, event_slug).await {
            Ok((races, skips)) => break (transaction, races, skips),
            Err(cal::Error::UnknownTeamStartGG { mh_series, mh_event, startgg_event, entrant_id, context: _ }) => if let Some(auth_token) = &global.config.startgg {
                let response = query_cached::<TeamMembersQuery>(&global.http_client, auth_token, team_members_query::Variables { entrant: entrant_id.clone() }).await?;
                let team_members_query::ResponseData {
                    entrant: Some(team_members_query::TeamMembersQueryEntrant {
                        participants: Some(participants),
                    }),
                } = response else { return Err(cal::Error::UnknownTeamStartGG { mh_series, mh_event, startgg_event, entrant_id, context: "no match on team members" }.into()) };
                let Ok(team_members_query::TeamMembersQueryEntrantParticipants {
                    user: Some(team_members_query::TeamMembersQueryEntrantParticipantsUser { //TODO if user is None, this is a participant without a start.gg account, match on display name or DM Fenhl about connecting manually, don't return error
                        id: Some(user_id),
                    }),
                }) = participants.into_iter().filter_map(identity).exactly_one() else { return Err(cal::Error::UnknownTeamStartGG { mh_series, mh_event, startgg_event, entrant_id, context: "no match on participants" }.into()) };
                let Some(user) = User::from_startgg(&mut *transaction, user_id).await? else { return Err(cal::Error::UnknownTeamStartGG { mh_series, mh_event, startgg_event, entrant_id, context: "no associated MH user" }.into()) };
                let Some(team) = Team::from_event_and_member(&mut transaction, event.series, &event.event, user.id).await? else { return Err(cal::Error::UnknownTeamStartGG { mh_series, mh_event, startgg_event, entrant_id, context: "no associated MH team for this event" }.into()) };
                sqlx::query!("UPDATE teams SET startgg_id = $1 WHERE id = $2", entrant_id as _, team.id as _).execute(&mut *transaction).await?;
                transaction.commit().await?;
                transaction = global.db_pool.begin().await?;
            } else {
                return Err(cal::Error::UnknownTeamStartGG { mh_series, mh_event, startgg_event, entrant_id, context: "no start.gg auth token" }.into())
            },
            Err(e) => return Err(e.into()),
        }
    })
}
