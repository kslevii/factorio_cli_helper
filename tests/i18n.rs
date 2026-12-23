use fac::i18n::{Lang, RU};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

struct Call {
    text: String,
    arguments: String,
    file: String,
}

fn calls(file: &Path, start: &str) -> Vec<Call> {
    let source = std::fs::read_to_string(file).unwrap();
    let mut out = vec![];
    for (at, _) in source.match_indices(start) {
        let rest = source[at + start.len()..].trim_start();
        let part_of_a_name = source[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_');
        if part_of_a_name || !rest.starts_with('"') {
            continue;
        }
        let mut literal = serde_json::Deserializer::from_str(rest).into_iter::<String>();
        let text = literal.next().unwrap().unwrap();
        let arguments = &rest[literal.byte_offset()..];
        let mut depth = 0;
        let end = arguments.find(|c| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            depth < 0
        });
        out.push(Call { text, arguments: arguments[..end.unwrap()].into(), file: file.display().to_string() });
    }
    out
}

fn files(dir: &Path, extension: &str, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, extension, out);
        } else if path.extension().is_some_and(|e| e == extension) {
            out.push(path);
        }
    }
}

fn placeholders(text: &str) -> BTreeSet<&str> {
    text.split('{').skip(1).map(|part| part.split_once('}').unwrap().0).collect()
}

#[test]
fn every_text_has_a_russian_translation() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let (mut rust, mut script) = (vec![], vec![]);
    files(&root.join("src"), "rs", &mut rust);
    files(&root.join("assets/web/src"), "ts", &mut script);
    let rust: Vec<Call> = rust.iter().flat_map(|f| calls(f, "tr!(")).collect();
    let script: Vec<Call> = script.iter().flat_map(|f| calls(f, "tr(")).collect();
    assert!(rust.len() > 50 && script.len() > 100, "{} and {}", rust.len(), script.len());

    let catalog: BTreeMap<String, String> = serde_json::from_str(RU).unwrap();
    for call in rust.iter().chain(&script) {
        let Some(russian) = catalog.get(&call.text) else { panic!("{}: \"{}\" is not in ru.json", call.file, call.text) };
        assert_eq!(placeholders(&call.text), placeholders(russian), "\"{}\"", call.text);
    }
    for call in &rust {
        for name in placeholders(&call.text) {
            assert!(call.arguments.contains(&format!("{name} = ")), "{}: \"{}\" has no value for {name}", call.file, call.text);
        }
    }
    let used: BTreeSet<&String> = rust.iter().chain(&script).map(|c| &c.text).collect();
    let extra: Vec<&String> = catalog.keys().filter(|k| !used.contains(k)).collect();
    assert!(extra.is_empty(), "unused texts in ru.json: {extra:#?}");
}

#[test]
fn language_comes_from_the_header() {
    assert_eq!(Lang::from_header("ru"), Lang::Ru);
    assert_eq!(Lang::from_header("ru-RU,ru;q=0.9,en-US;q=0.8"), Lang::Ru);
    assert_eq!(Lang::from_header("de-DE, en;q=0.8, ru;q=0.5"), Lang::En);
    assert_eq!(Lang::from_header(""), Lang::En);
}
