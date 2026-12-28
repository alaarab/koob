//! Turn actionable compiler messages into optional edits. The diagnostic may
//! be on a use, while the repair belongs on a declaration on another line.
use super::*;
use syntax::sites::Role;

pub(super) struct Fix {
    pub title: String,
    pub mark: Option<Value>,
    pub edit: Value,
}

fn span(line: u32, column: u32, width: u32) -> Value {
    let line = line.saturating_sub(1);
    json!({
        "start": {"line": line, "character": column},
        "end": {"line": line, "character": column + width},
    })
}

fn fix(title: String, range: Value, text: &str) -> Option<Fix> {
    Some(Fix { title, mark: None, edit: json!({"range": range, "newText": text}) })
}

impl Program {
    pub(super) fn repair(&self, problem: &Problem) -> Option<Fix> {
        let message = problem.text.as_str();
        let doc = || self.project.documents().find(|d| d.0 == problem.file);
        let names = &self.project.names;

        if let Some(word) = message.strip_prefix('`').and_then(|m| m.strip_suffix("` can't change, and neither can anything in it. Declare it with `let`")) {
            let sites = doc()?.3;
            let mut candidates = sites.named.get(&names.find(word)?)?.iter().filter_map(|&id| {
                let site = &sites.all[id];
                let Role::Local(bound) = site.role else { return None };
                (site.line == problem.line).then_some(bound)
            });
            let id = candidates.next()?;
            if !candidates.all(|other| other == id) { return None; }
            let &(line, col) = sites.constants.get(&id)?;
            return fix(format!("Declare `{word}` with `let`"), span(line, col, 5), "let");
        }

        if let Some((function, rest)) = message.split_once("` changes its own copy of `") {
            let sites = doc()?.3;
            let word = rest.split_once('`')?.0;
            let function = names.find(function.strip_prefix('`')?)?;
            let owner = sites.all[*sites.definitions.get(&function)?].owner;
            let &id = sites.named.get(&names.find(word)?)?.iter().find(|&&id| {
                sites.all[id].owner == owner && sites.annotations.contains_key(&id)
            })?;
            let site = &sites.all[id];
            return fix(format!("Pass `{word}` by reference"), span(site.line, site.column, 0), "ref ");
        }

        if let Some((before, after)) = message.split_once("` doesn't say so. Add `uses ") {
            let n = names.find(before.rsplit_once(", but `")?.1)?;
            let effects = after.strip_suffix("` after its parameters and return type")?;
            let (_, _, file, sites, _) = doc()?;
            let &(line, col) = sites.signatures.get(&n)?;
            let f = file.funcs.iter().find(|f| f.name == n)?;
            let prefix = if f.uses == 0 { " uses " } else { ", " };
            return fix(format!("Declare `{effects}` on `{}`", names.get(n)), span(line, col, 0), &format!("{prefix}{effects}"));
        }

        if let Some((_, after)) = message.split_once(". Write `import { ") {
            let import = after.strip_suffix("` at the top of this file")?;
            if import.contains(['\r', '\n', '`', '\\']) || import.matches('"').count() != 2 { return None; }
            let text = format!("import {{ {import}");
            return fix(text.clone(), span(1, 0, 0), &(text + "\n"));
        }

        // Never guess between two identical tokens, nor substitute examples
        // with placeholders from a diagnostic.
        let (word, replacement) = match message {
            "there is no `var` here: use `let`" => ("var", "let"),
            "there is no `fn` here: use `function`" => ("fn", "function"),
            _ => {
                let (before, after) = message.split_once(". Did you mean `")?;
                let replacement = after.strip_suffix("`?")?;
                let word = before.strip_suffix('`')?.rsplit_once('`')?.1;
                if word.contains('.') || replacement.starts_with('.') { return None; }
                (word, replacement)
            }
        };
        let column = syntax::identifier(self.project.source_text(problem.file), problem.line, word)?;
        let range = span(problem.line, column as u32, word.len() as u32);
        let mut fix = fix(format!("Replace with `{replacement}`"), range.clone(), replacement)?;
        fix.mark = Some(range);
        Some(fix)
    }
}
