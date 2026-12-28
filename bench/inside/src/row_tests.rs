//! Compare the same rule with copied lists and borrowed rows, including
//! failures between successful calls. Only the borrowed layout has a String.
use super::model::Sample;
use koob::{RowRule, Script};

koob::fields! {
    #[derive(Clone, Copy)]
    struct Plain { active: bool, weight: f64, id: i64 }
}

fn answer(value: Result<i64, String>) -> Result<i64, String> {
    value.map_err(|message| {
        // The three entry points report different file names and call traces.
        let first = message.lines().next().unwrap();
        first.split_once(".koob:").map_or(first, |(_, rest)| rest).trim().to_string()
    })
}

#[test]
fn borrowing_and_copying_with_constant_tables() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/rules/tables.koob");
    let mut live = RowRule::<Sample>::load_for::<3>(path, "tables").unwrap();
    let mut built = koob::built_rows!("tables", Sample).unwrap();
    let file = std::env::temp_dir().join(format!("tables-{}.koob", std::process::id()));
    let source = include_str!("../rules/tables.koob").to_string()
        + "\ntype Sample = { active: boolean, weight: number, id: int }\n";
    std::fs::write(&file, source).unwrap();
    let script = Script::load(&file).unwrap();
    std::fs::remove_file(file).unwrap();
    let copied = script.quick::<(&[Plain], &[i64], i64), i64>("tables").unwrap();

    let mut seed = 71u64;
    let mut next = |n| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 32) as usize % n
    };
    let mut results = [0; 3];
    for turn in 0..1000 {
        let len = [0, 1, 2, 5, 12][next(5)];
        let rows: Vec<_> = (0..len).map(|i| Sample {
            active: next(2) == 1,
            label: format!("private {i}"),
            weight: [0.25, 0.75, 1., f32::NAN][next(4)],
            id: if next(20) == 0 { i64::MAX } else { next(100) as i64 },
        }).collect();
        let plain: Vec<_> = rows.iter().map(|r| Plain {
            active: r.active, weight: r.weight.into(), id: r.id,
        }).collect();
        let width = [0, 1, 2, 3, 3, 7, 8, 9][next(8)];
        let near: Vec<_> = (0..width).map(|_| {
            if len == 0 || next(10) == 0 {
                [-1, len as i64, i64::MIN, i64::MAX, 1 << 61][next(5)]
            } else {
                next(len) as i64
            }
        }).collect();
        let i = next(10) as i64;
        let expected = answer(copied.call((&plain, &near, i)));
        for limit in [1_000_000, next(16) as i64] {
            live.limit = limit;
            built.limit = limit;
            let got = answer(live.one(&rows, &near, i));
            assert_eq!(got, answer(built.one(&rows, &near, i)), "turn {turn}, limit {limit}");
            if limit == 1_000_000 {
                assert_eq!(got, expected, "turn {turn}, indices {near:?}");
                results[usize::from(got.is_err())] += 1;
            } else if got.as_ref().is_err_and(|e| e.contains("too long")) {
                results[2] += 1;
            }
            if let Ok(window) = <[i64; 3]>::try_from(near.as_slice()) {
                for rule in [&live, &built] {
                    let mut out = [-77; 3];
                    let batch = rule.call(&rows, &[window; 3], &mut out);
                    let mut completed = 0;
                    for slot in 0..3 {
                        let Ok(one) = rule.one(&rows, &near, slot as i64) else { break };
                        assert_eq!(out[slot], one);
                        completed += 1;
                    }
                    if completed == 3 {
                        batch.unwrap();
                    } else {
                        let message = batch.unwrap_err();
                        assert!(message.contains(&format!("batch item {completed}:")), "{message}");
                        assert!(out[completed..].iter().all(|&x| x == -77));
                    }
                }
            }
        }
    }
    assert!(results.iter().all(|&n| n > 0), "answers, errors and timeouts: {results:?}");
}
