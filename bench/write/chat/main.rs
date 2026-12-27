use std::collections::{BTreeMap, VecDeque};
use std::io::{self, BufWriter, Write};

struct Member {
    online: bool,
    seen: usize,
}

struct Message {
    id: usize,
    body: String,
}

#[derive(Default)]
struct Room {
    members: BTreeMap<String, Member>,
    history: VecDeque<Message>,
    last: usize,
}

impl Room {
    fn join(&mut self, name: &str) -> Vec<String> {
        let member = self.members.entry(name.to_owned()).or_insert(Member {
            online: false,
            seen: self.last,
        });
        if member.online {
            return vec!["already connected".into()];
        }
        let mut replies = vec![format!("joined {name}")];
        let missed = self.last - member.seen;
        if missed > self.history.len() {
            replies.push(format!("gap {name} {}", missed - self.history.len()));
        }
        for message in &self.history {
            if message.id > member.seen {
                replies.push(format!("to {name} {} {}", message.id, message.body));
            }
        }
        member.online = true;
        member.seen = self.last;
        replies
    }

    fn say(&mut self, sender: &str, words: &[&str]) -> Vec<String> {
        if !self.members.get(sender).is_some_and(|m| m.online) {
            return vec!["offline".into()];
        }
        self.last += 1;
        let body = format!("{sender} {}", words.join(" "));
        let mut replies = Vec::new();
        for (name, member) in &mut self.members {
            if member.online {
                replies.push(format!("to {name} {} {body}", self.last));
                member.seen = self.last;
            }
        }
        self.history.push_back(Message { id: self.last, body });
        if self.history.len() > 3 {
            self.history.pop_front();
        }
        replies
    }

    fn handle(&mut self, command: &str) -> Vec<String> {
        let words: Vec<_> = command
            .split(|c: char| c.is_ascii_whitespace() || c == '\x0b')
            .filter(|s| !s.is_empty())
            .collect();
        match words.as_slice() {
            [] => vec![],
            ["join", name] => self.join(name),
            ["drop", name] => match self.members.get_mut(*name) {
                Some(member) if member.online => {
                    member.online = false;
                    vec![format!("dropped {name}")]
                }
                _ => vec!["offline".into()],
            },
            ["say", name, body @ ..] if !body.is_empty() => self.say(name, body),
            _ => vec!["invalid command".into()],
        }
    }
}

fn main() -> io::Result<()> {
    let mut out = BufWriter::new(io::stdout().lock());
    let mut room = Room::default();
    for command in io::stdin().lines() {
        for reply in room.handle(&command?) {
            writeln!(out, "{reply}")?;
        }
        out.flush()?;
    }
    Ok(())
}

#[test]
fn reconnect_replays_only_once() {
    let mut room = Room::default();
    for cmd in ["join A", "join B", "say B one", "drop A", "say B two"] {
        room.handle(cmd);
    }
    assert_eq!(room.handle("join A"), ["joined A", "to A 2 B two"]);
    room.handle("drop A");
    assert_eq!(room.handle("join A"), ["joined A"]);
    assert_eq!(room.handle("join C"), ["joined C"]);
}

#[test]
fn offline_rejections_leave_no_gap() {
    let mut room = Room::default();
    room.handle("join A");
    room.handle("drop A");
    assert_eq!(room.handle("say A no"), ["offline"]);
    assert_eq!(room.handle("join A"), ["joined A"]);
    assert_eq!(room.handle("say A a\x0bb"), ["to A 1 A a b"]);
}
