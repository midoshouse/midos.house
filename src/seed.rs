use {
    async_compression::tokio::{
        bufread::ZstdDecoder,
        write::ZstdEncoder,
    },
    futures::stream::Stream,
    hyper::header::{
        CONTENT_DISPOSITION,
        CONTENT_ENCODING,
        LINK,
    },
    rocket::{
        fs::NamedFile,
        http::Header,
        response::content::RawJson,
    },
    rocket_util::OptSuffix,
    tokio::io::{
        AsyncBufRead,
        AsyncReadExt as _,
        BufReader,
    },
    crate::prelude::*,
};

#[cfg(unix)] pub(crate) const DIR: &str = "/var/www/midos.house/seed";
#[cfg(windows)] pub(crate) const DIR: &str = "C:/Users/fenhl/games/zelda/oot/midos-house-seeds";

/// 19 is the maximum compression level that uses a window size ≤ 8 MiB, which is the maximum allowed by the HTTP content coding (https://www.iana.org/assignments/http-parameters)
pub(crate) const COMPRESSION_LEVEL: async_compression::Level = async_compression::Level::Precise(19);

/// Whether to roll seeds on the `riir` branch instead of `dev-fenhl`. Can be disabled in case of bugs on `riir`.
pub(crate) const ALLOW_RIIR: bool = false; //TODO investigate bug with weird camera in graveyard and missing shops

/// ootrandomizer.com seeds are deleted after 60 days (https://discord.com/channels/274180765816848384/1248210891636342846/1257367685658837126)
const WEB_TIMEOUT: Duration = Duration::from_hours(60 * 24);

pub(crate) type Settings = serde_json::Map<String, serde_json::Value>;

pub(crate) trait HashIconExt {
    fn to_html(&self) -> RawHtml<String>;
}

impl HashIconExt for HashIcon {
    fn to_html(&self) -> RawHtml<String> {
        html! {
            @match self {
                Self::DekuStick => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/deku-stick.png"), srcset = format!("{} 10x", static_url!("hash-icon-500/deku-stick.png")));
                Self::DekuNut => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/deku-nut.png"), srcset = format!("{} 10x", static_url!("hash-icon-500/deku-nut.png")));
                Self::Bow => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/bow.svg"));
                Self::Slingshot => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/slingshot.svg"));
                Self::FairyOcarina => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/fairy-ocarina.svg"));
                Self::Bombchu => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/bombchu.png"), srcset = format!("{} 10x", static_url!("hash-icon-500/bombchu.png")));
                Self::Longshot => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/longshot.svg"));
                Self::Boomerang => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/boomerang.svg"));
                Self::LensOfTruth => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/lens-of-truth.svg"));
                Self::Beans => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/beans.svg"));
                Self::MegatonHammer => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/megaton-hammer.svg"));
                Self::BottledFish => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/bottled-fish.png"));
                Self::BottledMilk => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/bottled-milk.png"));
                Self::MaskOfTruth => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/mask-of-truth.svg"));
                Self::SoldOut => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/sold-out.png"), srcset = format!("{} 10x", static_url!("hash-icon-500/sold-out.png")));
                Self::Cucco => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/cucco.png"));
                Self::Mushroom => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/mushroom.png"));
                Self::Saw => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/saw.png"));
                Self::Frog => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/frog.png"));
                Self::MasterSword => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/master-sword.svg"));
                Self::MirrorShield => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/mirror-shield.svg"));
                Self::KokiriTunic => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/kokiri-tunic.png"));
                Self::HoverBoots => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/hover-boots.png"));
                Self::SilverGauntlets => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/silver-gauntlets.svg"));
                Self::GoldScale => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/gold-scale.svg"));
                Self::StoneOfAgony => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/stone-of-agony.png"), srcset = format!("{} 10x", static_url!("hash-icon-500/stone-of-agony.png")));
                Self::SkullToken => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/skull-token.svg"));
                Self::HeartContainer => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/heart-container.png"), srcset = format!("{} 10x", static_url!("hash-icon-500/heart-container.png")));
                Self::BossKey => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/boss-key.png"), srcset = format!("{} 10x", static_url!("hash-icon-500/boss-key.png")));
                Self::Compass => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/compass.png"), srcset = format!("{} 10x", static_url!("hash-icon-500/compass.png")));
                Self::Map => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/map.png"), srcset = format!("{} 10x", static_url!("hash-icon-500/map.png")));
                Self::BigMagic => img(class = "hash-icon", alt = self.to_string(), src = static_url!("hash-icon/big-magic.svg"));
            }
        }
    }
}

trait ButtonExt {
    fn to_html(&self) -> RawHtml<String>;
}

impl ButtonExt for Button {
    fn to_html(&self) -> RawHtml<String> {
        html! {
            @match self {
                //TODO SVG
                Self::A => img(class = "password-icon", alt = char::from(*self), src = static_url!("button/a.png"));
                Self::CDown => img(class = "password-icon", alt = char::from(*self), src = static_url!("button/c-down.png"));
                Self::CRight => img(class = "password-icon", alt = char::from(*self), src = static_url!("button/c-right.png"));
                Self::CLeft => img(class = "password-icon", alt = char::from(*self), src = static_url!("button/c-left.png"));
                Self::CUp => img(class = "password-icon", alt = char::from(*self), src = static_url!("button/c-up.png"));
                Self::L => img(class = "password-icon", alt = char::from(*self), src = static_url!("button/l.png"));
                Self::R => img(class = "password-icon", alt = char::from(*self), src = static_url!("button/r.png"));
                Self::Z => img(class = "password-icon", alt = char::from(*self), src = static_url!("button/z.png"));
            }
        }
    }
}

#[derive(Debug, Default, Clone)]
#[cfg_attr(unix, derive(Protocol))]
pub(crate) struct Data {
    pub(crate) file_hash: Option<[HashIcon; 5]>,
    pub(crate) password: Option<NEVec<Button>>,
    pub(crate) bingo: Option<BingoData>,
    pub(crate) files: Option<Files>,
    pub(crate) progression_spoiler: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[cfg_attr(unix, derive(Protocol))]
pub(crate) struct BingoData {
    pub(crate) url: Url,
    pub(crate) passphrase: String,
}

#[derive(Debug, Clone)]
#[cfg_attr(unix, derive(Protocol))]
pub(crate) enum Files {
    MidosHouse {
        file_stem: Cow<'static, str>,
        locked_spoiler_log_path: Option<String>,
    },
    OotrWeb {
        id: i64,
        gen_time: Timestamp,
        file_stem: Cow<'static, str>,
    },
    TriforceBlitz {
        is_dev: bool,
        uuid: Uuid,
        scheduled_spoiler_unlock: Option<Timestamp>,
    },
}

impl Data {
    pub(crate) fn from_db(
        start: Option<jiff_sqlx::Timestamp>,
        async_start1: Option<jiff_sqlx::Timestamp>,
        async_start2: Option<jiff_sqlx::Timestamp>,
        async_start3: Option<jiff_sqlx::Timestamp>,
        file_stem: Option<String>,
        locked_spoiler_log_path: Option<String>,
        web_id: Option<i64>,
        web_gen_time: Option<jiff_sqlx::Timestamp>,
        is_tfb_dev: bool,
        tfb_uuid: Option<Uuid>,
        hash1: Option<HashIcon>,
        hash2: Option<HashIcon>,
        hash3: Option<HashIcon>,
        hash4: Option<HashIcon>,
        hash5: Option<HashIcon>,
        password: Option<&str>,
        progression_spoiler: bool,
        bingosync_url: Option<String>,
        bingo_passphrase: Option<String>,
    ) -> Self {
        Self {
            file_hash: match (hash1, hash2, hash3, hash4, hash5) {
                (Some(hash1), Some(hash2), Some(hash3), Some(hash4), Some(hash5)) => Some([hash1, hash2, hash3, hash4, hash5]),
                (None, None, None, None, None) => None,
                _ => unreachable!("only some hash icons present, should be prevented by SQL constraint"),
            },
            password: password.map(|pw| pw.chars().map(|note| note.try_into().expect("invalid ocarina note in password, should be prevented by SQL constraint")).collect_vec().try_into().expect("invalid password length, should be prevented by SQL constraint")),
            bingo: if let (Some(url), Some(passphrase)) = (bingosync_url, bingo_passphrase) {
                Some(BingoData { url: url.parse().expect("invalid Bingosync URL in database"), passphrase })
            } else {
                None
            },
            files: match (file_stem, locked_spoiler_log_path, web_id, web_gen_time, tfb_uuid) {
                (_, _, _, _, Some(uuid)) => Some(Files::TriforceBlitz { is_dev: is_tfb_dev, uuid, scheduled_spoiler_unlock: None }),
                (Some(file_stem), _, Some(id), Some(gen_time), None) => Some(Files::OotrWeb { id, gen_time: gen_time.into(), file_stem: Cow::Owned(file_stem) }),
                (Some(file_stem), locked_spoiler_log_path, Some(id), None, None) => Some(if let Some(first_start) = [start, async_start1, async_start2, async_start3].into_iter().filter_map(identity).map(Timestamp::from).min() {
                    Files::OotrWeb { id, gen_time: first_start - Duration::from_hours(24), file_stem: Cow::Owned(file_stem) }
                } else {
                    Files::MidosHouse { file_stem: Cow::Owned(file_stem), locked_spoiler_log_path }
                }),
                (Some(file_stem), locked_spoiler_log_path, None, _, None) => Some(Files::MidosHouse { file_stem: Cow::Owned(file_stem), locked_spoiler_log_path }),
                (None, _, _, _, None) => None,
            },
            progression_spoiler,
        }
    }

    pub(crate) async fn extra(&self, global: &GlobalState) -> Result<ExtraData, ExtraDataError> {
        /// If some other part of the log like settings or version number can't be parsed, we may still be able to read the file hash and password from the log
        #[derive(Deserialize)]
        struct SparseSpoilerLog {
            file_hash: [HashIcon; 5],
            password: Option<NEVec<Button>>,
        }

        let mut locked_spoiler_log_path = None;
        let mut progression_spoiler = self.progression_spoiler;
        let mut extra = ExtraData {
            spoiler_status: SpoilerStatus::NotFound,
            file_hash: self.file_hash,
            password: self.password.clone(),
            bingo: self.bingo.clone(),
            world_count: None,
            chests: ChestAppearances::random(),
        };
        match &self.files {
            Some(Files::MidosHouse { file_stem, .. } | Files::OotrWeb { file_stem, .. }) => {
                locked_spoiler_log_path = sqlx::query_scalar!(r#"SELECT locked_spoiler_log_path AS "locked_spoiler_log_path!" FROM races WHERE file_stem = $1 AND locked_spoiler_log_path IS NOT NULL"#, file_stem).fetch_optional(&global.db_pool).await?;
                if let Some(row) = sqlx::query!("SELECT locked_spoiler_log_path, progression_spoiler, bingosync_url, bingo_passphrase FROM seed_metadata WHERE file_stem = $1", file_stem).fetch_optional(&global.db_pool).await? {
                    if locked_spoiler_log_path.is_none() {
                        locked_spoiler_log_path = row.locked_spoiler_log_path;
                    }
                    progression_spoiler = progression_spoiler || row.progression_spoiler;
                    if let (Some(url), Some(passphrase)) = (row.bingosync_url, row.bingo_passphrase) {
                        extra.bingo = Some(BingoData { url: url.parse().expect("invalid Bingosync URL in database"), passphrase });
                    }
                }
            }
            None | Some(Files::TriforceBlitz { .. }) => {}
        }
        let spoiler_data = if let Some(locked_spoiler_log_path) = locked_spoiler_log_path && fs::exists(&locked_spoiler_log_path).await? {
            Some((PathBuf::from(locked_spoiler_log_path), false, false))
        } else {
            match &self.files {
                Some(Files::MidosHouse { file_stem, .. } | Files::OotrWeb { file_stem, .. }) => {
                    let mut spoiler_path = Path::new(DIR).join(format!("{file_stem}_Spoiler.json"));
                    if fs::exists(&spoiler_path).await? {
                        Some((spoiler_path, false, true))
                    } else {
                        spoiler_path.add_extension("zst");
                        fs::exists(&spoiler_path).await?.then(|| (spoiler_path, true, true))
                    }
                }
                None | Some(Files::TriforceBlitz { .. }) => None,
            }
        };
        if let Some((spoiler_path, compressed, unlocked)) = spoiler_data {
            let log = if compressed {
                let mut buf = Vec::default();
                ZstdDecoder::new(BufReader::new(File::open(&spoiler_path).await?)).read_to_end(&mut buf).await.at(&spoiler_path)?;
                String::from_utf8(buf)?
            } else {
                fs::read_to_string(&spoiler_path).await?
            };
            extra.spoiler_status = if unlocked {
                if progression_spoiler {
                    SpoilerStatus::UnlockedProgression
                } else {
                    SpoilerStatus::Unlocked
                }
            } else {
                if progression_spoiler {
                    SpoilerStatus::Progression(spoiler_path)
                } else {
                    SpoilerStatus::Locked
                }
            };
            if let Ok(log) = serde_json::from_str::<SpoilerLog>(&log) {
                extra.file_hash.get_or_insert(log.file_hash);
                if let Some(password) = &log.password {
                    extra.password.get_or_insert_with(|| password.clone());
                }
                extra.world_count = Some(log.settings[0].world_count);
                if unlocked || progression_spoiler && log.settings[0].user_message == "Spoiler Log Tournament" { // keeping chests random for locked spoilers to avoid leaking seed info; this progression spoiler format (but not the other one) includes the chests in Mido's house
                    extra.chests = ChestAppearances::from(log);
                }
            } else if let Ok(log) = serde_json::from_str::<SparseSpoilerLog>(&log) {
                extra.file_hash.get_or_insert(log.file_hash);
                if let Some(password) = &log.password {
                    extra.password.get_or_insert_with(|| password.clone());
                }
            }
        }
        //TODO if file_hash.is_none() and a patch file is available, read the file hash from the patched rom?
        Ok(extra)
    }
}

#[derive(Debug, thiserror::Error, IsNetworkError)]
pub(crate) enum ExtraDataError {
    #[error(transparent)] Io(#[from] wheel::io::Error),
    #[error(transparent)] #[is_network_error = false] Json(#[from] serde_json::Error),
    #[error(transparent)] #[is_network_error = false] Sql(#[from] sqlx::Error),
    #[error(transparent)] #[is_network_error = false] Utf8(#[from] std::string::FromUtf8Error),
}

pub(crate) struct ExtraData {
    spoiler_status: SpoilerStatus,
    pub(crate) file_hash: Option<[HashIcon; 5]>,
    pub(crate) password: Option<NEVec<Button>>,
    pub(crate) bingo: Option<BingoData>,
    pub(crate) world_count: Option<NonZero<u8>>,
    chests: ChestAppearances,
}

enum SpoilerStatus {
    UnlockedProgression,
    Unlocked,
    Progression(PathBuf),
    Locked,
    NotFound,
}

pub(crate) async fn save_spoiler_buf(file_stem: &str, mut spoiler_log: impl AsyncBufRead + Unpin) -> wheel::io::Result {
    let unlocked_spoiler_log_path = Path::new(DIR).join(format!("{file_stem}_Spoiler.json.zst"));
    let mut writer = ZstdEncoder::with_quality(File::create_new(&unlocked_spoiler_log_path).await?, COMPRESSION_LEVEL);
    io::copy_buf(
        &mut spoiler_log,
        &mut writer,
    ).await.at(&unlocked_spoiler_log_path)?;
    writer.shutdown().await.at(&unlocked_spoiler_log_path)?; // write zstd trailer
    writer.into_inner().flush().await.at(unlocked_spoiler_log_path)?; // make sure data is actually written to writer
    Ok(())
}

pub(crate) async fn publish_spoiler(file_stem: &str, locked_spoiler_log_path: impl AsRef<Path>) -> wheel::io::Result {
    let locked_spoiler_log_path = locked_spoiler_log_path.as_ref();
    let unlocked_spoiler_log_path = Path::new(DIR).join(format!("{file_stem}_Spoiler.json.zst"));
    let mut writer = ZstdEncoder::with_quality(File::create_new(&unlocked_spoiler_log_path).await?, COMPRESSION_LEVEL);
    io::copy(
        &mut File::open(locked_spoiler_log_path).await?,
        &mut writer,
    ).await.at2(locked_spoiler_log_path, &unlocked_spoiler_log_path)?;
    writer.shutdown().await.at(&unlocked_spoiler_log_path)?; // write zstd trailer
    writer.into_inner().flush().await.at(unlocked_spoiler_log_path)?; // make sure data is actually written to writer
    fs::remove_file(locked_spoiler_log_path).await?;
    Ok(())
}

pub(crate) async fn table_cell(global: &GlobalState, now: Timestamp, seed: &Data, spoiler_logs: bool, show_password: bool, add_hash_url: Option<uri::Origin<'_>>) -> Result<RawHtml<String>, ExtraDataError> {
    let extra = seed.extra(global).await?;
    let mut seed_links = match seed.files {
        Some(Files::OotrWeb { id, gen_time, .. }) if gen_time > now - WEB_TIMEOUT => Some(html! {
            a(href = format!("https://ootrandomizer.com/seed/get?id={id}")) : "View";
        }),
        Some(Files::OotrWeb { ref file_stem, .. } | Files::MidosHouse { ref file_stem, .. }) => Some(html! {
            a(href = format!("/seed/{file_stem}.{}", if let Some(world_count) = extra.world_count {
                if world_count.get() > 1 { "zpfz" } else { "zpf" }
            } else if fs::exists(Path::new(DIR).join(format!("{file_stem}.zpfz"))).await? {
                "zpfz"
            } else {
                "zpf"
            })) : "Patch File";
            @if spoiler_logs {
                @match extra.spoiler_status {
                    SpoilerStatus::UnlockedProgression => {
                        : " • ";
                        a(href = format!("/seed/{file_stem}_Progression.json")) : "Progression Spoiler";
                        : " • ";
                        a(href = format!("/seed/{file_stem}_Spoiler.json")) : "Full Spoiler";
                    }
                    SpoilerStatus::Unlocked => {
                        : " • ";
                        a(href = format!("/seed/{file_stem}_Spoiler.json")) : "Spoiler Log";
                    }
                    SpoilerStatus::Progression(_) => {
                        : " • ";
                        a(href = format!("/seed/{file_stem}_Progression.json")) : "Progression Spoiler";
                    }
                    SpoilerStatus::Locked | SpoilerStatus::NotFound => {}
                }
            }
        }),
        Some(Files::TriforceBlitz { is_dev, uuid, .. }) => Some(html! {
            a(href = if is_dev {
                format!("https://dev.triforceblitz.com/seeds/{uuid}")
            } else {
                format!("https://triforceblitz.com/seed/{uuid}")
            }) : "View";
        }),
        None => None,
    };
    if extra.file_hash.is_none() {
        if let Some(add_hash_url) = add_hash_url {
            seed_links = Some(html! {
                @if let Some(seed_links) = seed_links {
                    : seed_links;
                    : " • ";
                }
                a(class = "button", href = add_hash_url.to_string()) : "Add Hash";
            });
        }
    }
    if let Some(BingoData { url, passphrase }) = extra.bingo {
        seed_links = Some(html! {
            @if let Some(seed_links) = seed_links {
                : seed_links;
                br;
            }
            a(href = url) : "Bingo Board";
            : " — password: ";
            code : passphrase;
        });
    }
    Ok(match (extra.file_hash, show_password, &extra.password, seed_links) {
        (None, false, _, None) | (None, _, None, None) => html! {},
        (None, false, _, Some(seed_links)) | (None, _, None, Some(seed_links)) => seed_links,
        (_, _, _, None) => html! {
            div(class = "seed-icons") {
                @if let Some(file_hash) = extra.file_hash {
                    div(class = "hash") {
                        @for hash_icon in file_hash {
                            : hash_icon.to_html();
                        }
                    }
                }
                @if show_password && let Some(password) = extra.password {
                    div(class = "password") {
                        @for note in password {
                            : note.to_html();
                        }
                    }
                }
            }
        },
        (_, _, _, Some(seed_links)) => html! {
            div(class = "seed") {
                div(class = "seed-icons") {
                    @if let Some(file_hash) = extra.file_hash {
                        div(class = "hash") {
                            @for hash_icon in file_hash {
                                : hash_icon.to_html();
                            }
                        }
                    }
                    @if show_password && let Some(password) = extra.password {
                        div(class = "password") {
                            @for note in password {
                                : note.to_html();
                            }
                        }
                    }
                }
                div(class = "seed-links") : seed_links;
            }
        },
    })
}

pub(crate) async fn table(global: &GlobalState, seeds: impl Stream<Item = Data>, spoiler_logs: bool, show_password: bool) -> Result<RawHtml<String>, ExtraDataError> {
    let mut seeds = pin!(seeds);
    let now = Timestamp::now();
    Ok(html! {
        table(class = "seeds") {
            thead {
                tr {
                    th : "Seed";
                }
            }
            tbody {
                @while let Some(seed) = seeds.next().await {
                    tr {
                        td : table_cell(global, now, &seed, spoiler_logs, show_password, None).await?;
                    }
                }
            }
        }
    })
}

pub(crate) struct AcceptEncoding {
    accepts_zstd: bool,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum AcceptEncodingError {
    #[error("unexpected character in Accept-Encoding header")]
    Parse(char),
    #[error("unexpected Accept-Encoding header format")]
    ParseOther,
}

#[rocket::async_trait]
impl<'r> FromRequest<'r> for AcceptEncoding {
    type Error = AcceptEncodingError;

    async fn from_request(request: &'r Request<'_>) -> request::Outcome<Self, Self::Error> {
        let mut has_header = false;
        let mut allow_other = false;
        for mut rest in request.headers().get(http::header::ACCEPT_ENCODING.as_str()) {
            has_header = true;
            while let Some(c) = rest.chars().next() {
                match c {
                    ' ' | '\t' | ',' => rest = &rest[1..],
                    '!' | '#' | '$' | '%' | '&' | '\'' | '*' | '+' | '-' | '.' | '^' | '_' | '`' | '|' | '~' | '0'..='9' | 'A'..='Z' | 'a'..='z' => {
                        let (_, token, new_rest) = regex_captures!(r"^([!#$%&'*+\-.^_`|~0-9A-Za-z]+)(.*)$", rest).unwrap();
                        rest = new_rest;
                        let allowed = 'qvalue: loop {
                            match rest.chars().next() {
                                Some(' ' | '\t') => rest = &rest[1..],
                                Some(';') => {
                                    rest = &rest[1..];
                                    loop {
                                        match rest.chars().next() {
                                            None => return Outcome::Error((Status::BadRequest, AcceptEncodingError::ParseOther)),
                                            Some(' ' | '\t') => rest = &rest[1..],
                                            Some('Q' | 'q') => {
                                                let Some((_, qvalue, new_rest)) = regex_captures!(r"^[Qq]=(0(?:\.[0-9]{0,3})?|1(?:\.0{0,3})?)(.*)$", rest) else { return Outcome::Error((Status::BadRequest, AcceptEncodingError::ParseOther)) };
                                                rest = new_rest;
                                                break 'qvalue qvalue.parse::<f32>().unwrap() > 0.0;
                                            }
                                            Some(c) => return Outcome::Error((Status::BadRequest, AcceptEncodingError::Parse(c))),
                                        }
                                    }
                                }
                                _ => break true,
                            }
                        };
                        if token.eq_ignore_ascii_case("zstd") {
                            return Outcome::Success(Self { accepts_zstd: allowed })
                        } else if token == "*" {
                            allow_other = allowed;
                        }
                    }
                    _ => return Outcome::Error((Status::BadRequest, AcceptEncodingError::Parse(c))),
                }
            }
        }
        Outcome::Success(Self {
            accepts_zstd: !has_header || allow_other,
        })
    }
}

#[derive(Responder)]
pub(crate) enum GetResponse {
    Page(RawHtml<String>),
    #[response(content_type = "application/octet-stream")]
    Patch {
        inner: NamedFile,
        content_disposition: Header<'static>,
    },
    Spoiler {
        inner: RawJson<Vec<u8>>,
        content_disposition: Header<'static>,
        link: Header<'static>,
    },
    #[response(content_type = "application/json")]
    CompressedSpoiler {
        inner: Vec<u8>,
        content_disposition: Header<'static>,
        content_encoding: Header<'static>,
        link: Header<'static>,
    },
}

#[derive(Debug, thiserror::Error, rocket_util::Error)]
pub(crate) enum GetError {
    #[error(transparent)] ExtraData(#[from] ExtraDataError),
    #[error(transparent)] FsJson(#[from] fs::JsonError),
    #[error(transparent)] Io(#[from] wheel::io::Error),
    #[error(transparent)] Json(#[from] serde_json::Error),
    #[error(transparent)] Page(#[from] PageError),
    #[error(transparent)] Process(#[from] wheel::process::Error),
    #[error(transparent)] Sql(#[from] sqlx::Error),
    #[error("unsupported user message for progression spoiler")]
    UnknownProgressionSpoilerFormat,
}

impl<E: Into<GetError>> From<E> for StatusOrError<GetError> {
    fn from(e: E) -> Self {
        Self::Err(e.into())
    }
}

#[rocket::get("/seed/<filename>")]
pub(crate) async fn get(global: &GlobalState, me: Option<User>, uri: Origin<'_>, accept_encoding: AcceptEncoding, filename: OptSuffix<'_, &str>) -> Result<GetResponse, StatusOrError<GetError>> {
    let OptSuffix(file_stem, suffix) = filename;
    if !regex_is_match!("^[0-9A-Za-z_-]+$", file_stem) { return Err(StatusOrError::Status(Status::NotFound)) }
    Ok(match suffix {
        Some(suffix @ ("zpf" | "zpfz")) => {
            let path = Path::new(DIR).join(format!("{file_stem}.{suffix}"));
            GetResponse::Patch {
                inner: match NamedFile::open(&path).await {
                    Ok(file) => file,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(StatusOrError::Status(Status::NotFound)),
                    Err(e) => return Err(e).at(path).map_err(|e| StatusOrError::Err(GetError::Io(e))),
                },
                content_disposition: Header::new(CONTENT_DISPOSITION.as_str(), "attachment"),
            }
        }
        Some("json") => if let Some(file_stem) = file_stem.strip_suffix("_Progression") {
            let extra = Data {
                password: None, // not displayed
                bingo: None,
                files: Some(Files::MidosHouse {
                    file_stem: Cow::Owned(file_stem.to_owned()),
                    locked_spoiler_log_path: None,
                }),
                file_hash: None,
                progression_spoiler: false,
            }.extra(global).await?;
            let (spoiler_path, compressed) = match extra.spoiler_status {
                SpoilerStatus::UnlockedProgression => {
                    let mut spoiler_path = Path::new(DIR).join(format!("{file_stem}_Spoiler.json"));
                    if fs::exists(&spoiler_path).await? {
                        (spoiler_path, false)
                    } else {
                        spoiler_path.add_extension("zst");
                        (spoiler_path, true)
                    }
                }
                SpoilerStatus::Progression(locked_spoiler_log_path) => (locked_spoiler_log_path, false),
                SpoilerStatus::Unlocked | SpoilerStatus::Locked | SpoilerStatus::NotFound => return Err(StatusOrError::Status(Status::NotFound)),
            };
            let spoiler = if compressed {
                async {
                    let mut buf = Vec::default();
                    ZstdDecoder::new(BufReader::new(File::open(&spoiler_path).await?)).read_to_end(&mut buf).await.at(spoiler_path)?;
                    Ok(serde_json::from_slice(&buf)?)
                }.await
            } else {
                fs::read_json::<serde_json::Value>(spoiler_path).await.map_err(GetError::from)
            };
            let spoiler = match spoiler {
                Ok(spoiler) => spoiler,
                Err(GetError::Io(wheel::io::Error { inner, .. })) if inner.kind() == io::ErrorKind::NotFound => return Err(StatusOrError::Status(Status::NotFound)),
                Err(e) => return Err(e.into()),
            };
            GetResponse::Spoiler {
                inner: RawJson(match spoiler.as_object().and_then(|spoiler| spoiler.get("settings")).and_then(|settings| settings.as_object()).and_then(|settings| settings.get("user_message")).and_then(|user_message| user_message.as_str()) {
                    Some("Spoiler Log Tournament") => serde_json::to_vec_pretty(&sl::progression_spoiler(spoiler)),
                    Some("Triforce Blitz Progression Spoiler") => serde_json::to_vec_pretty(&tfb::progression_spoiler(spoiler)),
                    _ => return Err(StatusOrError::Err(GetError::UnknownProgressionSpoilerFormat)),
                }?),
                content_disposition: Header::new(CONTENT_DISPOSITION.as_str(), "inline"),
                // may not work in all browsers, see https://bugzilla.mozilla.org/show_bug.cgi?id=1185705
                link: Header::new(LINK.as_str(), format!(r#"<{}>; rel="icon"; sizes="1024x1024""#, uri!(favicon::favicon_png(Suffix(extra.chests.textures(), "png"))))),
            }
        } else {
            let spoiler_path = Path::new(DIR).join(format!("{file_stem}.json"));
            let mut compressed_spoiler_path = spoiler_path.clone();
            compressed_spoiler_path.add_extension("zst");
            let spoiler = match fs::read(&compressed_spoiler_path).await {
                Ok(spoiler) => {
                    let mut decompressed_spoiler = Vec::default();
                    ZstdDecoder::new(&*spoiler).read_to_end(&mut decompressed_spoiler).await.at(compressed_spoiler_path)?;
                    if accept_encoding.accepts_zstd {
                        let chests = match serde_json::from_slice::<SpoilerLog>(&decompressed_spoiler) {
                            Ok(spoiler) => ChestAppearances::from(spoiler),
                            Err(e) => {
                                eprintln!("failed to add favicon to {file_stem}.json: {e} ({e:?})");
                                if let Environment::Production = Environment::default() {
                                    wheel::night_report(&format!("{}/error", night_path()), Some(&format!("failed to add favicon to {file_stem}.json: {e} ({e:?})"))).await?;
                                }
                                ChestAppearances::random()
                            }
                        };
                        return Ok(GetResponse::CompressedSpoiler {
                            inner: spoiler,
                            content_disposition: Header::new(CONTENT_DISPOSITION.as_str(), "inline"),
                            content_encoding: Header::new(CONTENT_ENCODING.as_str(), "zstd"),
                            // may not work in all browsers, see https://bugzilla.mozilla.org/show_bug.cgi?id=1185705
                            link: Header::new(LINK.as_str(), format!(r#"<{}>; rel="icon"; sizes="1024x1024""#, uri!(favicon::favicon_png(Suffix(chests.textures(), "png"))))),
                        })
                    } else {
                        decompressed_spoiler
                    }
                }
                Err(wheel::io::Error { inner, .. }) if inner.kind() == io::ErrorKind::NotFound => match fs::read(spoiler_path).await {
                    Ok(spoiler) => spoiler,
                    Err(wheel::io::Error { inner, .. }) if inner.kind() == io::ErrorKind::NotFound => return Err(StatusOrError::Status(Status::NotFound)),
                    Err(e) => return Err(e.into()),
                },
                Err(e) => return Err(e.into()),
            };
            let chests = match serde_json::from_slice::<SpoilerLog>(&spoiler) {
                Ok(spoiler) => ChestAppearances::from(spoiler),
                Err(e) => {
                    eprintln!("failed to add favicon to {file_stem}.json: {e} ({e:?})");
                    if let Environment::Production = Environment::default() {
                        wheel::night_report(&format!("{}/error", night_path()), Some(&format!("failed to add favicon to {file_stem}.json: {e} ({e:?})"))).await?;
                    }
                    ChestAppearances::random()
                }
            };
            GetResponse::Spoiler {
                inner: RawJson(spoiler),
                content_disposition: Header::new(CONTENT_DISPOSITION.as_str(), "inline"),
                // may not work in all browsers, see https://bugzilla.mozilla.org/show_bug.cgi?id=1185705
                link: Header::new(LINK.as_str(), format!(r#"<{}>; rel="icon"; sizes="1024x1024""#, uri!(favicon::favicon_png(Suffix(chests.textures(), "png"))))),
            }
        },
        Some(_) => return Err(StatusOrError::Status(Status::NotFound)),
        None => {
            let extra = Data {
                password: None, // not displayed
                bingo: None,
                files: Some(Files::MidosHouse {
                    file_stem: Cow::Owned(file_stem.to_owned()),
                    locked_spoiler_log_path: None,
                }),
                file_hash: None,
                progression_spoiler: false,
            }.extra(global).await?;
            let patch_suffix = if let Some(world_count) = extra.world_count {
                if world_count.get() > 1 { "zpfz" } else { "zpf" }
            } else if fs::exists(Path::new(DIR).join(format!("{file_stem}.zpfz"))).await? {
                "zpfz"
            } else {
                "zpf"
            };
            GetResponse::Page(page(global.db_pool.begin().await?, global, &me, &uri, PageStyle { kind: PageKind::Center, ..PageStyle::new(extra.chests) }, "Seed — Mido's House", html! {
                @if let Some(hash) = extra.file_hash {
                    h1(class = "hash") {
                        @for hash_icon in hash {
                            : hash_icon.to_html();
                        }
                    }
                } else {
                    h1 : "Seed";
                }
                @if let Some(BingoData { url, passphrase }) = extra.bingo {
                    p {
                        a(class = "button", href = &url) {
                            : favicon(&url);
                            : "Bingo Board";
                        }
                        : " — password: ";
                        code : passphrase;
                    }
                }
                @match extra.spoiler_status {
                    SpoilerStatus::UnlockedProgression => div(class = "button-row") {
                        a(class = "button", href = format!("/seed/{file_stem}.{patch_suffix}")) : "Patch File";
                        a(class = "button", href = format!("/seed/{file_stem}_Progression.json")) : "Progression Spoiler";
                        a(class = "button", href = format!("/seed/{file_stem}_Spoiler.json")) : "Full Spoiler";
                    }
                    SpoilerStatus::Unlocked => div(class = "button-row") {
                        a(class = "button", href = format!("/seed/{file_stem}.{patch_suffix}")) : "Patch File";
                        a(class = "button", href = format!("/seed/{file_stem}_Spoiler.json")) : "Spoiler Log";
                    }
                    SpoilerStatus::Progression(_) => {
                        div(class = "button-row") {
                            a(class = "button", href = format!("/seed/{file_stem}.{patch_suffix}")) : "Patch File";
                            a(class = "button", href = format!("/seed/{file_stem}_Progression.json")) : "Progression Spoiler";
                        }
                        p : "Full spoiler log locked (race is still in progress)";
                    }
                    SpoilerStatus::Locked => {
                        div(class = "button-row") {
                            a(class = "button", href = format!("/seed/{file_stem}.{patch_suffix}")) : "Patch File";
                        }
                        p : "Spoiler log locked (race is still in progress)";
                    }
                    SpoilerStatus::NotFound => {
                        div(class = "button-row") {
                            a(class = "button", href = format!("/seed/{file_stem}.{patch_suffix}")) : "Patch File";
                        }
                        p : "Spoiler log not found";
                    }
                }
            }).await?)
        }
    })
}
