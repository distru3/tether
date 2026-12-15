//! Categories: the built-in taxonomy plus the rules about what may be blocked.

use serde::{Deserialize, Serialize};

use crate::model::CategoryId;

/// Governs what the UI will *let* the user do with a category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CategoryKind {
    /// Normal category: can carry a daily time budget and be blocked.
    Limitable,
    /// Always-on content filter with no time budget. Offering "2 hours of
    /// gambling per day" would be absurd, so the UI only exposes an on/off
    /// switch for these.
    BlockOnly,
    /// Tracked and reported, but never blockable.
    ///
    /// This is a safety rail, not a limitation: blocking your terminal, file
    /// manager or the screentime app itself is how a self-control tool turns
    /// into an unusable machine and a support ticket.
    NeverBlock,
}

/// A category as shipped with the application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltinCategory {
    /// Stable identifier. Never change these: user limits reference them and
    /// the signature database keys off them.
    pub slug: &'static str,
    /// Default English display name; localised in the UI layer.
    pub name: &'static str,
    pub kind: CategoryKind,
    /// Default accent colour, as a hex string.
    pub color: &'static str,
}

/// A category as stored, including user-created ones.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Category {
    pub id: CategoryId,
    pub slug: String,
    pub name: String,
    pub kind: CategoryKind,
    pub color: String,
    pub builtin: bool,
}

/// The shipped taxonomy.
///
/// Social Media and Short-Form Video are deliberately separate even though they
/// overlap heavily, because "cut my doomscrolling but keep messaging" is the
/// single most common thing people actually want. The overlap is handled by an
/// app having one primary category and any number of tags.
pub const BUILTIN_CATEGORIES: &[BuiltinCategory] = &[
    BuiltinCategory {
        slug: "browsers",
        name: "Web browsing",
        kind: CategoryKind::Limitable,
        color: "#81411d",
    },
    BuiltinCategory {
        slug: "games",
        name: "Games",
        kind: CategoryKind::Limitable,
        color: "#8b5cf6",
    },
    BuiltinCategory {
        slug: "social-media",
        name: "Social Media",
        kind: CategoryKind::Limitable,
        color: "#3b82f6",
    },
    BuiltinCategory {
        slug: "short-form-video",
        name: "Short-Form Video",
        kind: CategoryKind::Limitable,
        color: "#ec4899",
    },
    BuiltinCategory {
        slug: "video-streaming",
        name: "Video & Streaming",
        kind: CategoryKind::Limitable,
        color: "#ef4444",
    },
    BuiltinCategory {
        slug: "music-audio",
        name: "Music & Audio",
        kind: CategoryKind::Limitable,
        color: "#22c55e",
    },
    BuiltinCategory {
        slug: "news",
        name: "News",
        kind: CategoryKind::Limitable,
        color: "#f97316",
    },
    BuiltinCategory {
        slug: "shopping",
        name: "Shopping",
        kind: CategoryKind::Limitable,
        color: "#eab308",
    },
    BuiltinCategory {
        slug: "communication",
        name: "Communication",
        kind: CategoryKind::Limitable,
        color: "#06b6d4",
    },
    BuiltinCategory {
        slug: "productivity",
        name: "Productivity & Office",
        kind: CategoryKind::Limitable,
        color: "#0ea5e9",
    },
    BuiltinCategory {
        slug: "creativity",
        name: "Creativity & Design",
        kind: CategoryKind::Limitable,
        color: "#a855f7",
    },
    BuiltinCategory {
        slug: "education",
        name: "Education & Reading",
        kind: CategoryKind::Limitable,
        color: "#14b8a6",
    },
    BuiltinCategory {
        slug: "finance",
        name: "Finance",
        kind: CategoryKind::Limitable,
        color: "#65a30d",
    },
    BuiltinCategory {
        slug: "ai-chatbots",
        name: "AI Assistants",
        kind: CategoryKind::Limitable,
        color: "#7c3aed",
    },
    BuiltinCategory {
        slug: "uncategorized",
        name: "Uncategorized",
        kind: CategoryKind::Limitable,
        color: "#94a3b8",
    },
    // Deliberately never blockable.
    BuiltinCategory {
        slug: "development",
        name: "Development & Tools",
        kind: CategoryKind::NeverBlock,
        color: "#64748b",
    },
    BuiltinCategory {
        slug: "utilities-system",
        name: "Utilities & System",
        kind: CategoryKind::NeverBlock,
        color: "#475569",
    },
    // Filter-only.
    BuiltinCategory {
        slug: "adult-content",
        name: "Adult Content",
        kind: CategoryKind::BlockOnly,
        color: "#be123c",
    },
    BuiltinCategory {
        slug: "gambling",
        name: "Gambling & Betting",
        kind: CategoryKind::BlockOnly,
        color: "#9f1239",
    },
];

/// Slug of Web browsing: browsers, until browser time splits them by site.
pub const BROWSERS_SLUG: &str = "browsers";

/// Slug assigned to anything the classifier cannot place.
pub const UNCATEGORIZED_SLUG: &str = "uncategorized";

pub fn builtin_by_slug(slug: &str) -> Option<&'static BuiltinCategory> {
    BUILTIN_CATEGORIES.iter().find(|c| c.slug == slug)
}

/// The eight kinds of app a person picks from (docs/adr/0008). Each holds
/// some of the fine categories, which stay for matching and under "More".
/// The slugs double as the design system's category hues.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Group {
    Games,
    Social,
    Video,
    Music,
    Chat,
    Work,
    Browse,
    Other,
}

impl Group {
    /// Every group, in the order the UI offers them.
    pub const ALL: [Group; 8] = [
        Group::Games,
        Group::Social,
        Group::Video,
        Group::Music,
        Group::Chat,
        Group::Work,
        Group::Browse,
        Group::Other,
    ];

    /// Stable identifier, also the hue name in the design system.
    pub fn slug(self) -> &'static str {
        match self {
            Group::Games => "games",
            Group::Social => "social",
            Group::Video => "video",
            Group::Music => "music",
            Group::Chat => "chat",
            Group::Work => "work",
            Group::Browse => "browse",
            Group::Other => "other",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Group> {
        Group::ALL.into_iter().find(|g| g.slug() == slug)
    }

    /// The group a fine category belongs to. Anything not listed (news,
    /// shopping, utilities, user-made categories) is Other.
    pub fn of_category(category_slug: &str) -> Group {
        match category_slug {
            "games" => Group::Games,
            "social-media" | "short-form-video" => Group::Social,
            "video-streaming" => Group::Video,
            "music-audio" => Group::Music,
            "communication" => Group::Chat,
            "productivity" | "creativity" | "education" | "finance" | "ai-chatbots"
            | "development" => Group::Work,
            BROWSERS_SLUG => Group::Browse,
            _ => Group::Other,
        }
    }

    /// The category an app gets when a person puts it in this group and it
    /// is not already in one of the group's categories.
    pub fn home_category(self) -> &'static str {
        match self {
            Group::Games => "games",
            Group::Social => "social-media",
            Group::Video => "video-streaming",
            Group::Music => "music-audio",
            Group::Chat => "communication",
            Group::Work => "productivity",
            Group::Browse => BROWSERS_SLUG,
            Group::Other => UNCATEGORIZED_SLUG,
        }
    }
}

impl Category {
    /// Whether a daily time budget may be attached to this category.
    pub fn accepts_time_limit(&self) -> bool {
        matches!(self.kind, CategoryKind::Limitable)
    }

    /// Whether members of this category may ever be blocked.
    pub fn blockable(&self) -> bool {
        matches!(self.kind, CategoryKind::Limitable | CategoryKind::BlockOnly)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_group_is_home_to_its_own_category() {
        for g in Group::ALL {
            assert_eq!(Group::of_category(g.home_category()), g, "{g:?}");
            assert_eq!(Group::from_slug(g.slug()), Some(g));
            assert!(builtin_by_slug(g.home_category()).is_some());
        }
        assert_eq!(Group::of_category("short-form-video"), Group::Social);
        assert_eq!(Group::of_category("my-own-category"), Group::Other);
    }

    #[test]
    fn slugs_are_unique() {
        let mut seen = HashSet::new();
        for c in BUILTIN_CATEGORIES {
            assert!(seen.insert(c.slug), "duplicate slug: {}", c.slug);
        }
    }

    #[test]
    fn uncategorized_exists_because_the_classifier_depends_on_it() {
        assert!(builtin_by_slug(UNCATEGORIZED_SLUG).is_some());
    }

    #[test]
    fn system_and_dev_categories_cannot_be_blocked() {
        for slug in ["development", "utilities-system"] {
            let c = builtin_by_slug(slug).expect("category present");
            assert_eq!(
                c.kind,
                CategoryKind::NeverBlock,
                "{slug} must not be blockable"
            );
        }
    }

    #[test]
    fn block_only_categories_reject_time_budgets() {
        for slug in ["adult-content", "gambling"] {
            let c = builtin_by_slug(slug).expect("category present");
            assert_eq!(c.kind, CategoryKind::BlockOnly);
        }
    }

    #[test]
    fn colors_are_hex() {
        for c in BUILTIN_CATEGORIES {
            assert!(
                c.color.starts_with('#') && c.color.len() == 7,
                "bad color on {}",
                c.slug
            );
        }
    }
}
