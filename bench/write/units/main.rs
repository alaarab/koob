use std::collections::HashMap;
use std::io::{self, Read};

const HEADER: &str = "id\thp\tcost\tupgrade";

fn valid_id(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn stat(s: &str) -> Option<i64> {
    let n = s.parse::<i64>().ok()?;
    (!s.starts_with('+') && (1..=1_000_000).contains(&n)).then_some(n)
}

fn check(input: &str) -> String {
    let mut lines = input.lines().enumerate();
    if lines.next() != Some((0, HEADER)) {
        return "1: header".into();
    }
    let mut costs = HashMap::new();
    let mut upgrades = Vec::new();
    let mut errors = Vec::new();
    let mut total_hp = 0;
    let mut total_cost = 0;
    for (index, row) in lines {
        if row.is_empty() {
            continue;
        }
        let n = index + 1;
        let fields: Vec<_> = row.split('\t').collect();
        let &[id, hp, cost, upgrade] = fields.as_slice() else {
            errors.push(format!("{n}: fields"));
            continue;
        };
        if !valid_id(id) {
            errors.push(format!("{n}: id"));
            continue;
        }
        if costs.contains_key(id) {
            errors.push(format!("{n}: duplicate {id}"));
            continue;
        }
        let Some(hp) = stat(hp) else {
            errors.push(format!("{n}: hp"));
            continue;
        };
        let Some(cost) = stat(cost) else {
            errors.push(format!("{n}: cost"));
            continue;
        };
        if upgrade != "-" && !valid_id(upgrade) {
            errors.push(format!("{n}: upgrade"));
            continue;
        }
        costs.insert(id, cost);
        total_hp += hp;
        total_cost += cost;
        if upgrade != "-" {
            upgrades.push((n, cost, upgrade));
        }
    }
    for (n, cost, target) in upgrades {
        match costs.get(target) {
            None => errors.push(format!("{n}: unknown {target}")),
            Some(&next) if next <= cost => errors.push(format!("{n}: {target} must cost more")),
            Some(_) => {}
        }
    }
    if errors.is_empty() {
        format!("{} units, {total_hp} hp, {total_cost} cost", costs.len())
    } else {
        errors.join("\n")
    }
}

fn main() -> io::Result<()> {
    let mut input = String::new();
    io::stdin().read_to_string(&mut input)?;
    println!("{}", check(&input));
    Ok(())
}

#[test]
fn header_and_forward_reference() {
    assert_eq!(check(""), "1: header");
    assert_eq!(check(HEADER), "0 units, 0 hp, 0 cost");
    let data = format!("{HEADER}\r\nA_2\t1\t1\tB\r\nB\t1000000\t3\t-\r\n");
    assert_eq!(check(&data), "2 units, 1000001 hp, 4 cost");
}

#[test]
fn malformed_numbers_do_not_reserve_ids() {
    for bad in ["", "0", "-1", "+1", " 2", "1.5", "1000001", "9223372036854775808"] {
        let data = format!("{HEADER}\na\t{bad}\t1\t-\na\t2\t1\t-");
        assert_eq!(check(&data), "2: hp");
    }
}

#[test]
fn row_diagnostics_precede_references() {
    let data = format!("{HEADER}\na\t1\t1\tb\n\nb\t3\t0\t-\na\t1\t1\t-");
    assert_eq!(check(&data), "4: cost\n5: duplicate a\n2: unknown b");
}

#[test]
fn id_syntax_and_self_upgrade() {
    let data = format!("{HEADER}\né\t5\t2\t-\na\t4\t3\ta\nb\t1\t8\t\nb\t8");
    assert_eq!(check(&data), "2: id\n4: upgrade\n5: fields\n3: a must cost more");
}
