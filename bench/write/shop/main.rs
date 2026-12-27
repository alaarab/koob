use std::io::{self, BufWriter, Write};

#[derive(Clone, Debug, Default, PartialEq)]
struct Player {
    name: String,
    gold: i64,
    score: i64,
    runes: i64,
    passed: bool,
    voted: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Card {
    name: &'static str,
    price: i64,
    points: i64,
    left: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Table {
    players: Vec<Player>,
    cards: Vec<Card>,
    round: usize,
    turn: usize,
}

impl Table {
    fn open_round(&mut self) -> String {
        self.turn = self.round % 2;
        self.round += 1;
        for player in &mut self.players {
            player.gold = 5;
            player.score = 0;
            player.runes = 0;
            player.passed = false;
            player.voted = false;
        }
        self.cards = vec![
            Card { name: "claw", price: 3, points: 5, left: 2 },
            Card { name: "shield", price: 2, points: 3, left: 2 },
            Card { name: "rune", price: 1, points: 1, left: 2 },
        ];
        format!("round {} turn {}", self.round, self.players[self.turn].name)
    }

    fn result(&self) -> String {
        let a = &self.players[0];
        let b = &self.players[1];
        let verdict = match a.score.cmp(&b.score) {
            std::cmp::Ordering::Equal => "draw".to_owned(),
            std::cmp::Ordering::Greater => format!("win {}", a.name),
            std::cmp::Ordering::Less => format!("win {}", b.name),
        };
        format!("round {} {} {} {} {} {verdict}", self.round, a.name, a.score, b.name, b.score)
    }

    fn play(&mut self, command: &str) -> String {
        let words: Vec<_> = command
            .split(|c: char| c.is_ascii_whitespace() || c == '\x0b')
            .filter(|s| !s.is_empty())
            .collect();
        let (action, name) = match words.as_slice() {
            [] => return String::new(),
            ["buy", name, _] => ("buy", *name),
            [action, name] if *action != "buy" => (*action, *name),
            _ => return "invalid command".into(),
        };
        let seat = self.players.iter().position(|p| p.name == name);
        if action == "join" {
            if seat.is_some() { return "duplicate".into(); }
            if self.players.len() == 2 { return "full".into(); }
            self.players.push(Player { name: name.to_owned(), ..Player::default() });
            if self.players.len() == 1 { return format!("waiting {name}"); }
            return self.open_round();
        }
        let Some(i) = seat else { return "unknown player".into() };
        if self.players.len() < 2 { return "waiting for opponent".into(); }
        if self.players.iter().all(|p| p.passed) {
            if action != "again" { return "round over".into(); }
            if self.players[i].voted { return "already voted".into(); }
            self.players[i].voted = true;
            if self.players[1 - i].voted { return self.open_round(); }
            return format!("vote {name}");
        }
        if i != self.turn { return "out of turn".into(); }
        let player = &mut self.players[i];
        let reply = match action {
            "buy" => {
                let Some(card) = self.cards.iter_mut().find(|c| c.name == words[2]) else {
                    return "unknown card".into();
                };
                if card.left == 0 { return "sold out".into(); }
                if card.price > player.gold { return "too expensive".into(); }
                card.left -= 1;
                player.gold -= card.price;
                player.score += card.points;
                if card.name == "rune" {
                    player.runes += 1;
                    if player.runes == 2 { player.score += 3; }
                }
                format!("{name} gold {} ", player.gold)
            }
            "pass" => {
                player.passed = true;
                if self.players[1 - i].passed { return self.result(); }
                String::new()
            }
            _ => return "invalid command".into(),
        };
        if !self.players[1 - i].passed { self.turn = 1 - i; }
        format!("{reply}turn {}", self.players[self.turn].name)
    }
}

fn main() -> io::Result<()> {
    let mut out = BufWriter::new(io::stdout().lock());
    let mut table = Table::default();
    for command in io::read_to_string(io::stdin())?.lines() {
        let reply = table.play(command);
        if !reply.is_empty() { writeln!(out, "{reply}")?; }
    }
    out.flush()
}

#[test]
fn failed_purchases_keep_turn_gold_and_stock() {
    let mut table = Table::default();
    for cmd in ["join A", "join B", "buy A claw", "pass B"] {
        table.play(cmd);
    }
    let before = table.clone();
    assert_eq!(table.play("buy A claw"), "too expensive");
    assert_eq!(table.play("buy A cat"), "unknown card");
    assert_eq!(table, before);
}

#[test]
fn only_two_distinct_votes_reset_the_table() {
    let mut table = Table::default();
    for cmd in ["join A", "join B", "pass A", "pass B", "again B"] {
        table.play(cmd);
    }
    assert_eq!(table.play("again B"), "already voted");
    assert_eq!(table.play("again A"), "round 2 turn B");
    assert_eq!(table.play("buy B claw"), "B gold 2 turn A");
}

#[test]
fn vertical_tab_separates_words() {
    let mut table = Table::default();
    assert_eq!(table.play("join\x0bA"), "waiting A");
}
