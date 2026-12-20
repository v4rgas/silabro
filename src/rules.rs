use anyhow::{Context, Result, ensure};
use regex::Regex;

pub enum Rule {
    Lowercase,
    Replace(Regex, String),
}

pub fn parse(source: &str) -> Result<Vec<Rule>> {
    if source.trim().is_empty() {
        return Ok(vec![]);
    }
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Replacement {
        pattern: String,
        replace: String,
    }
    let items: Vec<serde_json::Value> = serde_json::from_str(source)
        .map_err(|e| anyhow::anyhow!("Expected a JSON array. Check line {}.", e.line()))?;
    let mut rules = Vec::new();
    for (i, item) in items.into_iter().enumerate() {
        if item == "lowercase" {
            rules.push(Rule::Lowercase);
            continue;
        }
        let invalid = || format!("Invalid rule {}. Check pattern and replace.", i + 1);
        let Replacement { pattern, replace } =
            serde_json::from_value(item).with_context(invalid)?;
        ensure!(!replace.chars().any(char::is_control), invalid());
        rules.push(Rule::Replace(
            Regex::new(&pattern).with_context(invalid)?,
            replace,
        ));
    }
    Ok(rules)
}

pub fn apply(rules: &[Rule], mut text: String) -> Result<String> {
    if rules.is_empty() {
        return Ok(text);
    }
    let limit = text.len() * 4 + 1024;
    for rule in rules {
        match rule {
            Rule::Lowercase => text = text.to_lowercase(),
            Rule::Replace(pattern, replace) => {
                let mut result = String::new();
                let mut end = 0;
                for caps in pattern.captures_iter(&text) {
                    let found = caps.get(0).unwrap();
                    result.push_str(&text[end..found.start()]);
                    caps.expand(replace, &mut result);
                    ensure!(result.len() <= limit, "Output too long.");
                    end = found.end();
                }
                result.push_str(&text[end..]);
                text = result;
            }
        }
        ensure!(text.len() <= limit, "Output too long.");
    }
    Ok(text.split_whitespace().collect::<Vec<_>>().join(" "))
}

#[test]
fn output_rules() {
    let rules = parse(r##"["lowercase",{"pattern":"[¿?]","replace":""},{"pattern":"ticket (\\d+)","replace":"#$1"}]"##).unwrap();
    assert_eq!(
        apply(&rules, "¿QUÉ? Ticket 42 y ticket 7".into()).unwrap(),
        "qué #42 y #7"
    );
    assert_eq!(apply(&rules, "¿?".into()).unwrap(), "");
    assert!(parse("").unwrap().is_empty());
    assert!(parse("lowercase").is_err());
    assert!(parse(r#"[{"pattern":"[","replace":""}]"#).is_err());
    assert!(parse(r#"[{"pattern":"x","replace":"\n"}]"#).is_err());
}
