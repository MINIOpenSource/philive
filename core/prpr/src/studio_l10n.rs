//! Direct Fluent (`prpr-l10n`) localization module for PhiLive Studio, Player, and Tournament UI.
//!
//! Backed by `core/prpr/locales/{zh-CN,en-US}/studio.ftl` and verified by `cargo test -p prpr --test l10n`.

use once_cell::sync::Lazy;
use std::collections::HashMap;

prpr_l10n::tl_file!("studio" __stl);

static STATIC_TABLES: Lazy<Vec<HashMap<&'static str, &'static str>>> = Lazy::new(|| {
    let bundles = prpr_l10n::create_bundles!("studio");
    let keys: Vec<&'static str> = include_str!("../locales/zh-CN/studio.ftl")
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            line.split_once(" = ").map(|(k, _)| k.trim())
        })
        .collect();

    bundles
        .iter()
        .map(|bundle| {
            let mut map = HashMap::with_capacity(keys.len());
            for &key in &keys {
                if let Some(msg) = bundle.get_message(key) {
                    if let Some(pat) = msg.value() {
                        let mut errors = Vec::new();
                        let val = bundle.format_pattern(pat, None, &mut errors);
                        let leaked: &'static str = Box::leak(val.into_owned().into_boxed_str());
                        map.insert(key, leaked);
                    }
                }
            }
            map
        })
        .collect()
});

/// Returns the static Fluent translation for `key` in the active `prpr-l10n` locale.
#[inline]
pub fn msg(key: &'static str) -> &'static str {
    let order = prpr_l10n::locale_order();
    for &idx in &order {
        if let Some(table) = STATIC_TABLES.get(idx) {
            if let Some(&val) = table.get(key) {
                return val;
            }
        }
    }
    key
}

/// Formats a parameterized Fluent key from `studio.ftl` into the active `prpr-l10n` locale.
#[inline]
pub fn msg_pairs(key: &'static str, pairs: &[(&'static str, String)]) -> String {
    let mut args = prpr_l10n::fluent_args![];
    for (k, v) in pairs {
        args.set(*k, v.as_str());
    }
    __stl!(key, &args).into_owned()
}

/// Direct Fluent lookup macro for `studio.ftl` usable across `prpr` and downstream crates (`philive`).
#[macro_export]
macro_rules! stl {
    ($key:literal) => {
        $crate::studio_l10n::msg($key)
    };
    ($key:literal, $($name:expr => $value:expr),+ $(,)?) => {
        $crate::studio_l10n::msg_pairs($key, &[$(($name, ($value).to_string())),+])
    };
}
