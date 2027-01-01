#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Locale {
    English,
    Indonesian,
    Arabic,
    Japanese,
    Vietnamese,
    ChineseSimplified,
    ChineseTraditional,
}

impl Locale {
    /// Resolve Android's ordered locale list, skipping any unsupported entries.
    pub fn from_android_tags<'a>(tags: impl IntoIterator<Item = &'a str>) -> Self {
        tags.into_iter()
            .find_map(Self::from_tag)
            .unwrap_or(Self::English)
    }

    pub fn tag(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Indonesian => "id",
            Self::Arabic => "ar",
            Self::Japanese => "ja",
            Self::Vietnamese => "vi",
            Self::ChineseSimplified => "zh-Hans",
            Self::ChineseTraditional => "zh-Hant",
        }
    }

    fn from_tag(tag: &str) -> Option<Self> {
        let mut parts = tag.trim().split(['-', '_']);
        match parts.next()?.to_ascii_lowercase().as_str() {
            "en" => Some(Self::English),
            "id" | "in" => Some(Self::Indonesian),
            "ar" => Some(Self::Arabic),
            "ja" => Some(Self::Japanese),
            "vi" => Some(Self::Vietnamese),
            "zh" => {
                let mut region_is_traditional = false;
                for part in parts {
                    match part.to_ascii_lowercase().as_str() {
                        "hant" => return Some(Self::ChineseTraditional),
                        "hans" => return Some(Self::ChineseSimplified),
                        "tw" | "hk" | "mo" => region_is_traditional = true,
                        _ => (),
                    }
                }
                Some(if region_is_traditional {
                    Self::ChineseTraditional
                } else {
                    Self::ChineseSimplified
                })
            }
            _ => None,
        }
    }
}
