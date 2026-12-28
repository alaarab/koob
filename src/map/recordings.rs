//! Which saved scripts could call a definition? Use the same checked code as
//! drive, but never compile or run it. A condition may keep a call from running.
use crate::project::{entry, Project};
use crate::syntax::MADE;
use crate::{drive, page};

pub(super) fn matching(p: &mut Project, file: usize, name: &str) -> Result<Vec<(String, u32)>, String> {
    let paths = p.replay_paths()?;
    if paths.is_empty() {
        return Ok(vec![]);
    }
    let game = drive::game(p)?;
    let first = p.file_names().len() - page::FILES.len();
    let mut found = vec![];
    let mut paths = paths.into_iter().peekable();
    while paths.peek().is_some() {
        // Bound the generated source per batch just as impact does.
        let mut batch = Vec::new();
        let mut bytes = 0;
        for path in paths.by_ref().take(512) {
            let text = crate::bots::read_recording(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            bytes += text.len();
            batch.push((path.display().to_string(), text));
            if bytes >= 256 * 1024 {
                break;
            }
        }
        let scripts: Vec<_> = batch.iter().map(|(path, text)| (path.as_str(), text.as_str())).collect();
        drive::checked_scripts(p, &game, &scripts, false, |prog, _, entries| {
            let reaches = super::reaches(prog, file, name);
            let via = |f: &str| entry(prog, f).is_some_and(|i| reaches[i]);
            let starts = via("start") || via(&format!("{MADE}.begins"));
            let steps = via(if entry(prog, "update").is_some() { "update" } else { "step" }) || via(&format!("{MADE}.rules"));
            let draws = via("draw");

            // Each translated expression has its original script's file and
            // line. The loop itself lives in a separate, generated file.
            let mut lines = vec![u32::MAX; batch.len()];
            for (i, (source, f)) in prog.funcs.iter().enumerate() {
                if (first..first + batch.len()).contains(source) && reaches[i] {
                    let at = &mut lines[*source - first];
                    *at = (*at).min(f.line);
                }
            }
            for ((path, _), (line, script)) in batch.iter().zip(lines.into_iter().zip(entries)) {
                let at = [starts.then_some(script.start), script.step.filter(|_| steps), script.draw.filter(|_| draws)];
                let line = at.into_iter().flatten().fold(line, u32::min);
                if line != u32::MAX {
                    found.push((path.clone(), line));
                }
            }
        })?;
    }
    Ok(found)
}
