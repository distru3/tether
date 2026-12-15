//! Sorting apps into categories (docs/adr/0007-app-categorization.md).
//!
//! The knowledge lives in `data/apps.txt`, embedded at build time; this
//! module parses it once and applies it. Rules are tried in order of trust:
//!
//! 1. the executable's file name, or a Store app's package name;
//! 2. a known game library folder (`crate::games::is_game_path`) or a path
//!    rule from the table;
//! 3. the publisher, matched exactly after normalising (no substrings, so
//!    "Microsoft Studios" is not a game studio by accident);
//! 4. last resort: a few words in the display name, and game engine file
//!    names (`crate::games::is_game_executable`).
//!
//! The result says which rule matched ([`Source`]), so the app list can show
//! why an app is where it is, and [`table_version`] changes with every edit
//! to the table, so the agent can sort again whatever a person has not
//! sorted by hand.
//!
//! The classifier's answer never overrides a person: callers apply it only to
//! apps that are not `user_classified`.

use std::sync::OnceLock;

use crate::model::AppKey;

const TABLE: &str = include_str!("../data/apps.txt");

/// Which rule placed an app. Stored with the app (`apps.classified_by`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Executable file name or Store package name from the table.
    Signature,
    /// A game library folder, or a path rule from the table.
    Path,
    /// The publisher, from the table.
    Publisher,
    /// Words in the display name, or a game-engine file name: a guess.
    Keyword,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Signature => "signature",
            Source::Path => "path",
            Source::Publisher => "publisher",
            Source::Keyword => "keyword",
        }
    }
}

/// A placement, as category slugs. The caller resolves them to ids.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Classification {
    pub primary: &'static str,
    pub tags: &'static [&'static str],
    pub source: Source,
    /// A proper name from the table, for apps known only by their file name.
    pub display_name: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Rule {
    Exe(&'static str),
    Package(&'static str),
    Path(&'static str),
    Publisher(&'static str),
}

#[derive(Debug)]
struct Entry {
    rule: Rule,
    primary: &'static str,
    tags: Vec<&'static str>,
    display_name: Option<&'static str>,
}

struct Table {
    entries: Vec<Entry>,
    version: String,
}

/// Parse the table. Malformed lines are a build-time bug: the tests reject
/// them, and at run time they are skipped rather than taking the agent down.
fn parse(text: &'static str) -> Result<Vec<Entry>, String> {
    let mut entries = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split('|').map(str::trim);
        let rule_text = fields.next().unwrap_or_default();
        let categories = fields
            .next()
            .ok_or_else(|| format!("line {}: no category", n + 1))?;
        let display_name = fields.next().filter(|s| !s.is_empty());
        if fields.next().is_some() {
            return Err(format!("line {}: too many fields", n + 1));
        }
        let (kind, value) = rule_text
            .split_once(':')
            .ok_or_else(|| format!("line {}: rule needs a kind", n + 1))?;
        if value.is_empty() {
            return Err(format!("line {}: empty rule", n + 1));
        }
        let rule = match kind {
            "exe" => Rule::Exe(value),
            "pkg" => Rule::Package(value),
            "path" => Rule::Path(value),
            "publisher" => Rule::Publisher(value),
            other => return Err(format!("line {}: unknown rule kind {other}", n + 1)),
        };
        let mut slugs = categories.split('+').map(str::trim);
        let primary = slugs
            .next()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("line {}: no category", n + 1))?;
        entries.push(Entry {
            rule,
            primary,
            tags: slugs.collect(),
            display_name,
        });
    }
    Ok(entries)
}

fn table() -> &'static Table {
    static TABLE_CELL: OnceLock<Table> = OnceLock::new();
    TABLE_CELL.get_or_init(|| Table {
        entries: parse(TABLE).unwrap_or_else(|e| {
            tracing::error!(error = %e, "the app list is malformed; sorting apps by rules only");
            Vec::new()
        }),
        version: format!("{:016x}", fnv1a(TABLE.as_bytes())),
    })
}

/// Changes whenever `data/apps.txt` changes.
pub fn table_version() -> &'static str {
    &table().version
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Legal-form words dropped from the end of a publisher name.
const LEGAL_SUFFIXES: &[&str] = &[
    "inc",
    "incorporated",
    "llc",
    "ltd",
    "limited",
    "corp",
    "corporation",
    "co",
    "company",
    "gmbh",
    "ag",
    "sa",
    "sas",
    "bv",
    "pte",
    "plc",
    "ab",
    "oy",
    "kk",
    "srl",
    "spa",
    "lp",
    "llp",
];

/// Lower case, punctuation as spaces, single spaces, legal suffixes dropped:
/// "Riot Games, Inc." and "riot games" compare equal; so do "JetBrains s.r.o."
/// and "jetbrains".
pub fn normalize_publisher(name: &str) -> String {
    let cleaned: String = name
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '&' {
                c
            } else {
                ' '
            }
        })
        .collect();
    let mut words: Vec<&str> = cleaned.split_whitespace().collect();
    loop {
        if words.ends_with(&["s", "r", "o"]) {
            words.truncate(words.len() - 3);
        } else if words.last().is_some_and(|w| LEGAL_SUFFIXES.contains(w)) {
            words.pop();
        } else {
            break;
        }
    }
    words.join(" ")
}

/// A Store app's package name: the family name before the publisher id,
/// from an AUMID such as `SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify`.
fn package_name(aumid: &str) -> &str {
    let family = aumid.split('!').next().unwrap_or(aumid);
    match family.rsplit_once('_') {
        Some((name, _publisher_id)) => name,
        None => family,
    }
}

fn hit(entry: &'static Entry, source: Source) -> Classification {
    Classification {
        primary: entry.primary,
        tags: &entry.tags,
        source,
        display_name: entry.display_name,
    }
}

/// The name to show for an executable, from its version resource: the file
/// description ("Google Chrome"), else the product name, else the file name
/// without `.exe`. Descriptions that only say what kind of file it is ("Java
/// Platform SE binary", "Application") fall through to the product name.
pub fn pick_display_name(
    description: Option<&str>,
    product: Option<&str>,
    file_name: &str,
) -> String {
    /// Whole descriptions that name a kind of file, not an app.
    const GENERIC: &[&str] = &["application", "executable", "launcher", "app"];
    let useful = |s: &&str| {
        let lower = s.trim().to_lowercase();
        !lower.is_empty()
            && !GENERIC.contains(&lower.as_str())
            && !lower.contains("platform se binary")
    };
    if let Some(d) = description.filter(useful) {
        return d.trim().to_string();
    }
    if let Some(p) = product.filter(useful) {
        return p.trim().to_string();
    }
    let stem = file_name.rsplit(['\\', '/']).next().unwrap_or(file_name);
    let stem = stem
        .strip_suffix(".exe")
        .or_else(|| stem.strip_suffix(".EXE"))
        .unwrap_or(stem);
    let mut chars = stem.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => stem.to_string(),
    }
}

/// Words in a display name that are safe enough to act on, as a last resort.
const NAME_KEYWORDS: &[(&str, &str)] = &[
    ("web browser", "browsers"),
    ("visual studio", "development"),
    ("compiler", "development"),
    ("debugger", "development"),
    ("photo editor", "creativity"),
    ("video editor", "creativity"),
    ("music player", "music-audio"),
    ("audio player", "music-audio"),
    ("media player", "video-streaming"),
    ("messenger", "communication"),
];

/// Place an app, or `None` to leave it uncategorized.
pub fn classify(
    key: &AppKey,
    display_name: Option<&str>,
    publisher: Option<&str>,
) -> Option<Classification> {
    let entries = &table().entries;

    // 1. Executable or Store package.
    match key {
        AppKey::WindowsAumid(aumid) => {
            let name = package_name(aumid);
            if let Some(e) = entries
                .iter()
                .find(|e| matches!(e.rule, Rule::Package(p) if p.eq_ignore_ascii_case(name)))
            {
                return Some(hit(e, Source::Signature));
            }
        }
        _ => {
            let file = key.basename().to_lowercase();
            if let Some(e) = entries
                .iter()
                .find(|e| matches!(e.rule, Rule::Exe(x) if x == file))
            {
                return Some(hit(e, Source::Signature));
            }
        }
    }

    // 2. Where it lives.
    if let AppKey::WindowsExe(path) = key {
        let lower = path.to_lowercase();
        if let Some(e) = entries
            .iter()
            .find(|e| matches!(e.rule, Rule::Path(p) if lower.contains(p)))
        {
            return Some(hit(e, Source::Path));
        }
        if crate::games::is_game_path(&lower) {
            return Some(Classification {
                primary: "games",
                tags: &[],
                source: Source::Path,
                display_name: None,
            });
        }
    }

    // 3. Who made it.
    if let Some(publisher) = publisher.map(normalize_publisher).filter(|p| !p.is_empty()) {
        if let Some(e) = entries
            .iter()
            .find(|e| matches!(e.rule, Rule::Publisher(p) if p == publisher))
        {
            return Some(hit(e, Source::Publisher));
        }
    }

    // 4. Guesses.
    if let Some(name) = display_name {
        let lower = name.to_lowercase();
        if let Some((_, slug)) = NAME_KEYWORDS.iter().find(|(word, _)| lower.contains(word)) {
            return Some(Classification {
                primary: slug,
                tags: &[],
                source: Source::Keyword,
                display_name: None,
            });
        }
    }
    if crate::games::is_game_executable(key.basename()) {
        return Some(Classification {
            primary: "games",
            tags: &[],
            source: Source::Keyword,
            display_name: None,
        });
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::category::{builtin_by_slug, CategoryKind};

    fn exe(path: &str) -> AppKey {
        AppKey::windows_exe(path)
    }

    #[test]
    fn the_table_parses_and_names_real_categories() {
        let entries = parse(TABLE).expect("apps.txt parses");
        assert!(
            entries.len() > 300,
            "the table should not shrink by accident"
        );
        for e in &entries {
            for slug in std::iter::once(&e.primary).chain(e.tags.iter()) {
                let c = builtin_by_slug(slug)
                    .unwrap_or_else(|| panic!("unknown category {slug} in {:?}", e.rule));
                assert_ne!(
                    c.kind,
                    CategoryKind::BlockOnly,
                    "apps never go in a site filter: {:?}",
                    e.rule
                );
            }
        }
    }

    #[test]
    fn the_table_has_no_duplicate_rules() {
        let entries = parse(TABLE).expect("apps.txt parses");
        let mut seen = std::collections::HashSet::new();
        for e in &entries {
            assert!(seen.insert(e.rule), "duplicate rule {:?}", e.rule);
        }
    }

    #[test]
    fn exe_rules_are_lower_case_file_names() {
        for e in parse(TABLE).expect("parses") {
            if let Rule::Exe(x) | Rule::Path(x) = e.rule {
                assert_eq!(x, x.to_lowercase(), "{x} must be lower case");
            }
            if let Rule::Exe(x) = e.rule {
                assert!(
                    !x.contains('\\') && !x.contains('/'),
                    "{x} must be a file name"
                );
            }
            if let Rule::Publisher(p) = e.rule {
                assert_eq!(p, normalize_publisher(p), "{p} must already be normalised");
            }
        }
    }

    #[test]
    fn malformed_lines_are_refused() {
        for bad in [
            "exe:a.exe",
            "a.exe | games",
            "zip:a | games",
            "exe: | games",
            "exe:a | games | A | x",
        ] {
            assert!(
                parse(Box::leak(bad.to_string().into_boxed_str())).is_err(),
                "{bad} should fail"
            );
        }
    }

    #[test]
    fn publishers_normalise_legal_forms_and_punctuation() {
        assert_eq!(normalize_publisher("Riot Games, Inc."), "riot games");
        assert_eq!(normalize_publisher("JetBrains s.r.o."), "jetbrains");
        assert_eq!(normalize_publisher("  Valve Corporation "), "valve");
        assert_eq!(normalize_publisher("Telegram FZ-LLC"), "telegram fz-llc");
        assert_eq!(normalize_publisher("Spotify AB"), "spotify");
    }

    #[test]
    fn a_loose_publisher_word_is_not_enough() {
        // "Studios" used to mean Games, whatever the studio made.
        assert!(classify(&exe("C:\\x\\film.exe"), None, Some("Microsoft Studios")).is_none());
        assert!(classify(
            &exe("C:\\x\\tool.exe"),
            None,
            Some("Some Interactive Media")
        )
        .is_none());
    }

    #[test]
    fn store_apps_match_by_package_name() {
        let key = AppKey::WindowsAumid("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify".into());
        let c = classify(&key, None, None).expect("spotify");
        assert_eq!(c.primary, "music-audio");
        assert_eq!(c.source, Source::Signature);
        assert_eq!(c.display_name, Some("Spotify"));
    }

    #[test]
    fn the_source_says_which_rule_matched() {
        let by_path = classify(
            &exe("C:\\Games\\Steam\\steamapps\\common\\Foo\\foo.exe"),
            None,
            None,
        )
        .expect("path");
        assert_eq!((by_path.primary, by_path.source), ("games", Source::Path));
        let by_publisher =
            classify(&exe("C:\\x\\client.exe"), None, Some("Riot Games, Inc.")).expect("publisher");
        assert_eq!(by_publisher.source, Source::Publisher);
        let by_name =
            classify(&exe("C:\\x\\viewer.exe"), Some("Fast Photo Editor"), None).expect("keyword");
        assert_eq!(
            (by_name.primary, by_name.source),
            ("creativity", Source::Keyword)
        );
        assert!(classify(&exe("C:\\random\\someapp.exe"), None, None).is_none());
    }

    #[test]
    fn display_names_prefer_the_description_then_the_product() {
        assert_eq!(
            pick_display_name(Some("Google Chrome"), Some("Google Chrome"), "chrome.exe"),
            "Google Chrome"
        );
        assert_eq!(
            pick_display_name(
                Some("Java(TM) Platform SE binary"),
                Some("Java(TM) Platform SE 21"),
                "javaw.exe"
            ),
            "Java(TM) Platform SE 21"
        );
        assert_eq!(
            pick_display_name(Some("  "), Some("Valheim"), "valheim.exe"),
            "Valheim"
        );
        assert_eq!(pick_display_name(None, None, "C:\\x\\mygame.exe"), "Mygame");
    }

    #[test]
    fn the_version_follows_the_table() {
        assert_eq!(table_version(), format!("{:016x}", fnv1a(TABLE.as_bytes())));
        assert_ne!(fnv1a(b"a"), fnv1a(b"b"));
    }

    /// Real app identities and where they belong. Misses are listed in the
    /// failure so the table can be fixed rather than the test loosened.
    #[test]
    fn accuracy_on_known_apps() {
        type Case<'a> = (&'a str, Option<&'a str>, Option<&'a str>, Option<&'a str>);
        let cases: &[Case] = &[
            ("C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe", None, Some("Google LLC"), Some("browsers")),
            ("C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe", None, None, Some("browsers")),
            ("C:\\Program Files\\Mozilla Firefox\\firefox.exe", None, None, Some("browsers")),
            ("C:\\Users\\a\\AppData\\Local\\BraveSoftware\\Brave-Browser\\Application\\brave.exe", None, None, Some("browsers")),
            ("C:\\Program Files (x86)\\Steam\\steam.exe", None, None, Some("games")),
            ("D:\\SteamLibrary\\steamapps\\common\\Hades\\x64\\Hades.exe", None, None, Some("games")),
            ("C:\\Riot Games\\VALORANT\\live\\VALORANT.exe", None, None, Some("games")),
            ("C:\\Program Files\\Epic Games\\Fortnite\\FortniteGame\\Binaries\\Win64\\FortniteClient-Win64-Shipping.exe", None, None, Some("games")),
            ("C:\\Program Files\\Palworld\\Palworld-Win64-Shipping.exe", None, None, Some("games")),
            ("C:\\x\\LeagueClient.exe", None, None, Some("games")),
            ("C:\\x\\client.exe", Some("Some game"), Some("Riot Games, Inc."), Some("games")),
            ("C:\\Users\\a\\AppData\\Local\\Discord\\app-1.0\\Discord.exe", None, None, Some("communication")),
            ("C:\\Users\\a\\AppData\\Roaming\\Spotify\\Spotify.exe", None, None, Some("music-audio")),
            ("C:\\Program Files\\VideoLAN\\VLC\\vlc.exe", None, None, Some("video-streaming")),
            ("C:\\Program Files\\Microsoft Office\\root\\Office16\\WINWORD.EXE", None, None, Some("productivity")),
            ("C:\\Program Files\\LibreOffice\\program\\soffice.bin", None, None, Some("productivity")),
            ("C:\\Users\\a\\AppData\\Local\\Programs\\Microsoft VS Code\\Code.exe", None, None, Some("development")),
            ("C:\\Program Files\\JetBrains\\x\\bin\\fleet.exe", None, Some("JetBrains s.r.o."), Some("development")),
            ("C:\\Program Files\\Adobe\\x\\Photoshop.exe", None, None, Some("creativity")),
            ("C:\\x\\design.exe", None, Some("Adobe Inc."), Some("creativity")),
            ("C:\\Windows\\explorer.exe", None, None, Some("utilities-system")),
            ("C:\\Program Files\\Tether\\Tether.exe", None, None, Some("utilities-system")),
            ("C:\\Program Files\\Tether\\bin\\screentime-session.exe", None, None, Some("utilities-system")),
            ("C:\\Users\\a\\AppData\\Local\\TikTok\\TikTok.exe", None, None, Some("short-form-video")),
            // A known game file name, whatever the publisher says.
            ("C:\\x\\forzahorizon5.exe", Some("Forza Horizon 5"), Some("Microsoft Studios"), Some("games")),
            ("C:\\x\\randomtool.exe", None, None, None),
            // Minecraft keyed by its game folder (st_core::hosted).
            ("C:\\Users\\a\\AppData\\Roaming\\.minecraft\\game", None, None, Some("games")),
            // Java on its own says nothing about the app.
            ("C:\\Program Files\\Java\\bin\\javaw.exe", None, None, None),
        ];
        let mut misses = Vec::new();
        for (path, name, publisher, want) in cases {
            let got = classify(&exe(path), *name, *publisher).map(|c| c.primary);
            if got != *want {
                misses.push(format!("{path}: want {want:?}, got {got:?}"));
            }
        }
        let aumids = [
            (
                "4DF9E0F8.Netflix_mcm4njqhnhss8!Netflix.App",
                "video-streaming",
            ),
            (
                "5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App",
                "communication",
            ),
            (
                "BytedancePte.Ltd.TikTok_6yccndn6064se!App",
                "short-form-video",
            ),
            ("Microsoft.MinecraftUWP_8wekyb3d8bbwe!App", "games"),
            (
                "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
                "utilities-system",
            ),
        ];
        for (aumid, want) in aumids {
            let got = classify(&AppKey::WindowsAumid(aumid.into()), None, None).map(|c| c.primary);
            if got != Some(want) {
                misses.push(format!("{aumid}: want {want}, got {got:?}"));
            }
        }
        assert!(misses.is_empty(), "misclassified:\n{}", misses.join("\n"));
    }
}
