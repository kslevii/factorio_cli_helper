use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::LazyLock;

pub const RU: &str = include_str!("../assets/web/ru.json");

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    En,
    Ru,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::En, Lang::Ru];

    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Ru => "ru",
        }
    }

    pub fn from_header(value: &str) -> Lang {
        value
            .split(',')
            .find_map(|part| {
                let code = part.split([';', '-']).next()?.trim();
                Lang::ALL.into_iter().find(|l| l.code().eq_ignore_ascii_case(code))
            })
            .unwrap_or_default()
    }
}

thread_local! {
    static CURRENT: Cell<Lang> = const { Cell::new(Lang::En) };
}

pub fn current() -> Lang {
    CURRENT.get()
}

pub fn with<T>(lang: Lang, work: impl FnOnce() -> T) -> T {
    let before = CURRENT.replace(lang);
    let out = work();
    CURRENT.set(before);
    out
}

macro_rules! tr {
    ($text:literal $(, $name:ident = $value:expr)* $(,)?) => {
        match $crate::i18n::current() {
            $crate::i18n::Lang::En => format!($text $(, $name = $value)*),
            $crate::i18n::Lang::Ru => $crate::i18n::translate($text, &[$((stringify!($name), $value.to_string())),*]),
        }
    };
}
pub(crate) use tr;

pub(crate) fn translate(text: &str, values: &[(&str, String)]) -> String {
    static CATALOG: LazyLock<BTreeMap<String, String>> =
        LazyLock::new(|| serde_json::from_str(RU).expect("ru.json is a map of strings"));
    let mut rest = CATALOG.get(text).map_or(text, String::as_str);
    let mut out = String::new();
    while let Some((before, tail)) = rest.split_once('{') {
        let (name, after) = tail.split_once('}').unwrap_or((tail, ""));
        out.push_str(before);
        out.push_str(values.iter().find(|(n, _)| *n == name).map_or("", |(_, v)| v));
        rest = after;
    }
    out + rest
}
