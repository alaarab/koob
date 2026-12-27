use std::io::{self, BufWriter, Read, Write};

#[derive(Clone, Copy, PartialEq)]
struct Point {
    x: i64,
    y: i64,
}

struct Course {
    cup: Point,
    pond: Point,
}

struct Round {
    ball: Point,
    score: i64,
}

impl Course {
    fn daily(day: i64) -> Self {
        Self {
            cup: Point {
                x: 9 + day % 4,
                y: 1 + day % 7,
            },
            pond: Point {
                x: 4 + day / 4 % 4,
                y: day / 7 % 6,
            },
        }
    }

    fn wet(&self, p: Point) -> bool {
        p.x == self.pond.x && (self.pond.y..self.pond.y + 4).contains(&p.y)
    }

    fn putt(&self, r: &mut Round, shot: &str) -> Option<()> {
        let &[direction, power @ b'1'..=b'9'] = shot.as_bytes() else {
            return None;
        };
        let (mut dx, mut dy) = match direction {
            b'L' => (-1, 0),
            b'R' => (1, 0),
            b'U' => (0, -1),
            b'D' => (0, 1),
            _ => return None,
        };
        if r.ball == self.cup {
            return Some(());
        }
        let from = r.ball;
        r.score += 1;
        for _ in 0..power - b'0' {
            if !(0..=12).contains(&(r.ball.x + dx)) {
                dx = -dx;
            }
            if !(0..=8).contains(&(r.ball.y + dy)) {
                dy = -dy;
            }
            r.ball.x += dx;
            r.ball.y += dy;
            if r.ball == self.cup {
                break;
            }
            if self.wet(r.ball) {
                r.score += 1;
                r.ball = from;
                break;
            }
        }
        Some(())
    }
}

fn space(c: char) -> bool {
    c.is_ascii_whitespace() || c == '\x0b'
}

fn play(row: &str) -> Option<String> {
    let mut words = row.split(space).filter(|s| !s.is_empty());
    let first = words.next()?;
    if !first.as_bytes()[0].is_ascii_digit() {
        return None;
    }
    let day = first.parse::<i64>().ok()?;
    if day > 99_999_999 {
        return None;
    }
    let course = Course::daily(day);
    let mut round = Round {
        ball: Point { x: 0, y: 4 },
        score: 0,
    };
    for shot in words {
        course.putt(&mut round, shot)?;
    }
    let won = round.ball == course.cup;
    let status = if won { "won" } else { "playing" };
    let mut board = format!("{day} {} {status}", round.score);
    for y in 0..=8 {
        board.push('\n');
        for x in 0..=12 {
            let p = Point { x, y };
            board.push(if p == round.ball {
                if won { '*' } else { 'B' }
            } else if p == course.cup {
                'O'
            } else if course.wet(p) {
                '~'
            } else {
                '.'
            });
        }
    }
    Some(board)
}

fn main() -> io::Result<()> {
    let mut out = BufWriter::new(io::stdout().lock());
    let mut input = String::new();
    io::stdin().read_to_string(&mut input)?;
    for row in input.lines() {
        if !row.trim_matches(space).is_empty() {
            writeln!(out, "{}", play(row).as_deref().unwrap_or("invalid"))?;
        }
    }
    out.flush()
}

#[test]
fn daily_layout_and_preview() {
    let c = Course::daily(27);
    assert_eq!((c.cup.x, c.cup.y, c.pond.x, c.pond.y), (12, 7, 6, 3));
    assert!(play("27").unwrap().starts_with("27 0 playing"));
}

#[test]
fn cup_stops_a_long_shot_and_ends_the_round() {
    assert!(play("0 R9 U8 D2").unwrap().starts_with("0 2 won"));
}

#[test]
fn bounce_and_water() {
    assert!(play("1 D9").unwrap().lines().nth(4).unwrap().starts_with('B'));
    let board = play("0 U2 R9").unwrap();
    let rows: Vec<_> = board.lines().collect();
    assert_eq!(rows[0], "0 3 playing");
    assert!(rows[3].starts_with('B'));
}

#[test]
fn invalid_input_even_after_a_win() {
    for s in ["-1", "+4", "100000000", "0 R9 U3 A5", "0 U0", "1 L10"] {
        assert!(play(s).is_none());
    }
}

#[test]
fn vertical_tabs_separate_strokes() {
    assert_eq!(play("0 R9\x0bU3"), play("0 R9 U3"));
}
