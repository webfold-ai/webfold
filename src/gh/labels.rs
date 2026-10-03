//! Red-flag display labels.
//!
//! Upstream ships a bilingual label table so the same flag reads correctly in
//! both the Chinese and English surfaces. Both are carried here rather than
//! picking one, because the label is presentation and dropping one language is
//! a product decision, not an implementation detail.

/// The twelve flags the v10 rubric can raise. Twelve, not ten: the risk module
/// added `social_only_dormant_profile` and `mostly_empty_repos` alongside the
/// original set.
const RED_FLAG_LABELS: &[(&str, &str, &str)] = &[
    (
        "new_account_mass_repos",
        "新账号短期创建大量仓库",
        "New account with unusually many repositories",
    ),
    (
        "mostly_forks",
        "几乎全部仓库为 Fork",
        "Mostly forked repositories",
    ),
    (
        "no_original_work",
        "没有非空原创仓库",
        "No non-empty original repositories",
    ),
    (
        "mostly_empty_repos",
        "大部分仓库内容为空",
        "Mostly empty repositories",
    ),
    (
        "follow_farming",
        "关注关系呈现异常增长特征",
        "Unusual follow-growth pattern",
    ),
    (
        "ghost_profile",
        "公开资料与开发活动都很少",
        "Very little public profile or development activity",
    ),
    (
        "burst_then_dormant",
        "短期爆发后长期沉寂",
        "Short activity burst followed by dormancy",
    ),
    (
        "social_only_dormant_profile",
        "社交数据较高但开发活动长期沉寂",
        "Social-only profile with dormant development activity",
    ),
    (
        "possible_star_inflation",
        "Star 分布存在异常膨胀迹象",
        "Possible star inflation",
    ),
    (
        "trivial_pr_farming",
        "大量低实质 PR 贡献",
        "High volume of trivial pull requests",
    ),
    (
        "templated_pr_flooding",
        "大量模板化 PR",
        "Templated pull-request flooding",
    ),
    (
        "high_pr_rejection",
        "PR 拒绝率异常偏高",
        "Unusually high pull-request rejection rate",
    ),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Zh,
    En,
}

impl Lang {
    pub fn parse(value: &str) -> Option<Lang> {
        match value {
            "zh" => Some(Lang::Zh),
            "en" => Some(Lang::En),
            _ => None,
        }
    }
}

/// The display label for a flag. An unknown flag falls back to its snake_case
/// key with underscores turned back into spaces, matching upstream.
pub fn red_flag_label(flag: &str, lang: Lang) -> &str {
    match RED_FLAG_LABELS.iter().find(|(key, _, _)| *key == flag) {
        Some((_, zh, en)) => match lang {
            Lang::Zh => zh,
            Lang::En => en,
        },
        None => "", // caller owns the fallback; see `red_flag_label_owned`
    }
}

/// Owned form of [`red_flag_label`] that applies the humanized fallback for an
/// unrecognized flag.
pub fn red_flag_label_owned(flag: &str, lang: Lang) -> String {
    match RED_FLAG_LABELS.iter().find(|(key, _, _)| *key == flag) {
        Some((_, zh, en)) => match lang {
            Lang::Zh => (*zh).to_string(),
            Lang::En => (*en).to_string(),
        },
        None => flag.replace('_', " "),
    }
}

/// Every flag the v10 rubric can raise, as `(key, zh, en)`.
pub fn all_labels() -> &'static [(&'static str, &'static str, &'static str)] {
    RED_FLAG_LABELS
}
