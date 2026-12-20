//! Build typed Rust accessors for the same locale registry the desktop UI reads.
//! Check keys and arguments at build time. The executable contains its own
//! compiled formatters and needs no external files or runtime format parser.
use serde_json::Value;
use std::{collections::BTreeMap, env, fmt::Write, fs, path::PathBuf};

type Bundle = BTreeMap<String, String>;

fn read(path: &str) -> Value {
    let path = PathBuf::from("../../locales").join(path);
    println!("cargo:rerun-if-changed={}", path.display());
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn fields(template: &str) -> Vec<&str> {
    let mut keys = Vec::new();
    for token in template.split('{').skip(1) {
        let name = token.split_once('}').expect("unclosed placeholder").0;
        assert!(name.starts_with(|c: char| c.is_ascii_lowercase()));
        assert!(name.chars().all(|c| c.is_ascii_lowercase() || c == '_'));
        if !keys.contains(&name) {
            keys.push(name);
        }
    }
    keys
}

fn main() {
    let registry = read("registry.json");
    let fallback = registry["fallback"].as_str().unwrap();
    let mut native = BTreeMap::<String, Bundle>::new();
    let mut areas = BTreeMap::<String, Bundle>::new();
    let mut code =
        format!("pub const FALLBACK:&str={fallback:?};\nconst LANGUAGES:&[(&str, &[&str])]=&[\n");
    for (tag, info) in registry["languages"].as_object().unwrap() {
        let matches: Vec<String> = serde_json::from_value(info["match"].clone()).unwrap();
        writeln!(code, "({tag:?}, &{matches:?}),").unwrap();
        native.insert(
            tag.clone(),
            serde_json::from_value(read(&format!("{tag}/native.json"))).unwrap(),
        );
        for (k, v) in read(&format!("{tag}/ui.json")).as_object().unwrap() {
            if let Some(key) = k.strip_prefix("area.") {
                areas
                    .entry(key.to_string())
                    .or_default()
                    .insert(tag.clone(), v.as_str().unwrap().into());
            }
        }
    }
    code.push_str("];\n");
    let base = &native[fallback];
    // This order is part of the call and on-disk journal format. Translators
    // can freely reorder named placeholders, including in the fallback locale.
    let fields_by_key: BTreeMap<String, Vec<String>> =
        serde_json::from_value(read("native-args.json")).unwrap();
    assert!(
        fields_by_key.keys().all(|key| base.contains_key(key)),
        "unknown native message signature"
    );
    for (locale, bundle) in &native {
        assert!(
            bundle.keys().eq(base.keys()),
            "native keys differ for {locale}"
        );
    }
    code.push_str("pub fn area_name(key:&str,lang:&str)->&'static str { match key {\n");
    let mut area_ids = String::new();
    for (key, names) in &areas {
        write!(code, "{key:?} => match lang {{").unwrap();
        for (tag, name) in names {
            writeln!(code, "{tag:?} => {name:?},").unwrap();
        }
        // Journal files from 0.1.0 stored Chinese area labels as identifiers.
        writeln!(code, "_ => {:?} }},", names[fallback]).unwrap();
        writeln!(area_ids, "{:?} => {key:?},", names["zh-CN"]).unwrap();
    }
    code.push_str("_ => \"\", } }\n");
    writeln!(
        code,
        "pub fn area_id(key:&str)->&str {{ match key {{ {area_ids} _=>key, }} }}"
    )
    .unwrap();

    // Older stores cleared the path and persisted only the localized failure.
    let missing: Vec<_> = native.values().map(|b| &b["file_missing"]).collect();
    writeln!(
        code,
        "pub(crate) const MISSING_ERRORS:&[&str]=&{missing:?};"
    )
    .unwrap();
    let mut events = String::new();
    let mut render = String::new();
    code.push_str("pub mod text {\n");
    for key in base.keys() {
        assert!(
            key.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
            "invalid native key {key}"
        );
        let args = fields_by_key
            .get(key)
            .map(|a| a.iter().map(String::as_str).collect::<Vec<_>>())
            .unwrap_or_default();
        let mut signature = String::new();
        let mut values = String::new();
        for arg in &args {
            write!(signature, "{arg}:impl std::fmt::Display,").unwrap();
            write!(values, "{arg}.to_string(),").unwrap();
        }
        let mut arms = String::new();
        for (tag, bundle) in &native {
            let actual = &bundle[key];
            let keys = fields(actual);
            assert!(
                keys.len() == args.len() && args.iter().all(|k| keys.contains(k)),
                "bad arguments for {tag}/{key}"
            );
            let value = if args.is_empty() {
                format!("{actual:?}")
            } else {
                format!("format!({actual:?})")
            };
            writeln!(arms, "{tag:?} => {value},").unwrap();
        }
        let expr = format!("match lang {{ {arms} _=>unreachable!(), }}");
        if let Some(name) = key.strip_prefix("event_") {
            writeln!(events, "pub fn {name}({signature})->super::Event {{ super::Event::new({name:?}, vec![{values}]) }}").unwrap();
            let expr = if args.is_empty() {
                format!("({expr}).to_owned()")
            } else {
                expr
            };
            writeln!(render, "({name:?},[{}])=>Some({expr}),", args.join(",")).unwrap();
        } else {
            let ty = if args.is_empty() {
                "&'static str"
            } else {
                "String"
            };
            writeln!(
                code,
                "pub fn {key}({signature})->{ty} {{ let lang=super::active(); {expr} }}"
            )
            .unwrap();
        }
    }
    writeln!(code, "}}\npub mod event {{ {events} }}").unwrap();
    writeln!(code,"impl Event {{pub(crate) fn render(&self,lang:&str)->Option<String> {{ match (self.key.as_str(), self.args.as_slice()) {{ {render} _=>None, }} }} }}").unwrap();
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("messages.rs"),
        code,
    )
    .unwrap();
}
