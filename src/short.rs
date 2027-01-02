//! A rule often looks at a few others for each thing that it moves: four players, or the eight places around it. How
//! many there are is the same for all rounds of the outer loop, but Clang doesn't know that. It then keeps one
//! copy of the inner loop, and the processor has to guess the branches of all rounds from one place.
//!
//! This asks for the length once, before the outer loop, and gives each of the shortest lengths a loop of its own. Clang
//! then writes out the inner rounds one after the other, each with what it knows from the one before.
use super::*;

/// The lengths that get a loop of their own.
const LENGTHS: std::ops::RangeInclusive<i64> = 1..=4;
/// How large the outer and the inner loop may be.
const OUTER: usize = 120;
const INNER: usize = 50;

/// `left` is how many instructions the program may still grow by.
pub(super) fn lists(b: &mut Body, left: &mut usize) {
    let mut set = vec![false; b.regs.len()];
    set[..b.params].fill(true);
    let code = std::mem::take(&mut b.code);
    b.code = block(code, &mut b.regs, set, left);
}

/// `set` holds the registers that surely have a value here.
fn block(code: Vec<Inst>, regs: &mut Vec<bool>, mut set: Vec<bool>, left: &mut usize) -> Vec<Inst> {
    let mut out = Vec::with_capacity(code.len());
    for mut i in code {
        registers(&mut crate::cores::shallow(&i), &mut |r, write| if write { set[*r as usize] = true });
        match &mut i {
            Inst::If(_, yes, no) => {
                for arm in [yes, no] {
                    *arm = block(std::mem::take(arm), regs, set.clone(), left);
                }
            }
            Inst::Loop(rounds, location) => {
                let cost = size(rounds) * LENGTHS.count();
                let list = (size(rounds) <= OUTER && cost <= *left).then(|| short(rounds)).flatten().filter(|&l| set[l as usize]);
                if let Some(list) = list {
                    *left -= cost;
                    let first = regs.len() as R;
                    regs.extend([false; 3]);
                    set.extend([true; 3]);
                    let (len, number, same) = (first, first + 1, first + 2);
                    let mut rest = vec![Inst::Loop(rounds.clone(), *location)];
                    for n in LENGTHS.rev() {
                        let mut own = rounds.clone();
                        fix(&mut own, list, n);
                        rest = vec![Inst::Int(number, n), Inst::Bin(Bin::Eq, same, len, number, NO_CALL), Inst::If(same, vec![Inst::Loop(own, *location)], rest)];
                    }
                    out.push(Inst::Len(len, list));
                    out.extend(rest);
                    continue;
                }
                *rounds = block(std::mem::take(rounds), regs, set.clone(), left);
            }
            _ => {}
        }
        out.push(i);
    }
    out
}

/// The list that an inner loop goes through, if each round of the outer one finds it with the same length.
fn short(outer: &[Inst]) -> Option<R> {
    let changed = written(outer);
    let mut lengths = HashMap::<R, Option<R>>::new();
    each(outer, &mut |i| {
        let list = if let Inst::Len(_, list) = i { Some(*list).filter(|l| changed.binary_search(l).is_err()) } else { None };
        registers(&mut crate::cores::shallow(i), &mut |r, write| if write {
            // A second write makes it no length any more.
            lengths.entry(*r).and_modify(|l| *l = None).or_insert(list);
        });
    });
    fn find(code: &[Inst], lengths: &HashMap<R, Option<R>>) -> Option<R> {
        code.iter().find_map(|i| match i {
            Inst::If(_, yes, no) => find(yes, lengths).or_else(|| find(no, lengths)),
            Inst::Loop(rounds, _) => inner(rounds, lengths),
            _ => None,
        })
    }
    find(outer, &lengths)
}

fn inner(rounds: &[Inst], lengths: &HashMap<R, Option<R>>) -> Option<R> {
    let [Inst::Bin(Bin::Lt, going, _, end, _), Inst::If(c, yes, no), rest @ ..] = rounds else { return None };
    // Without a branch in it, or with another loop, Clang does as well by itself. And what takes long hides the gain.
    let (mut branches, mut loops) = (false, false);
    each(rest, &mut |i| {
        branches |= matches!(i, Inst::If(..));
        loops |= matches!(i, Inst::Loop(..) | Inst::Call(..) | Inst::Given(..)) || matches!(i, Inst::Runtime(_, name, ..) if *name != "unique");
    });
    let plain = c == going && yes.is_empty() && matches!(no[..], [Inst::Break]);
    (plain && branches && !loops && size(rounds) <= INNER).then(|| lengths.get(end).copied().flatten()).flatten()
}

/// Says what the length of the list is wherever the code asks for it.
fn fix(code: &mut [Inst], list: R, n: i64) {
    for i in code {
        match i {
            Inst::Len(r, l) if *l == list => *i = Inst::Int(*r, n),
            Inst::If(_, yes, no) => [yes, no].into_iter().for_each(|arm| fix(arm, list, n)),
            Inst::Loop(rounds, _) => fix(rounds, list, n),
            _ => {}
        }
    }
}

#[test]
fn a_short_list_that_stays_gets_a_loop_for_each_length() {
    let loops = |body: &str| {
        let mut project = crate::project::Project::open("", false);
        project.add("near", &format!("type Near = {{ x: number, hits: int }}\nfunction near(ref all: Near[], ref few: number[]) {{\n{body}\n}}"));
        let mut n = 0;
        project.checked(|p| {
            let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == "near").unwrap();
            let b = crate::ir::Lower::func(p, &mut Default::default(), i);
            let (bodies, _) = program(p, &mut Default::default(), &[i], vec![b], &mut [], |_| true, true);
            bodies.iter().for_each(|b| each(&b.code, &mut |i| n += matches!(i, Inst::Loop(..)) as usize));
        }).unwrap();
        n
    };
    let count = "for (const f of few) { if (Math.abs(f - all[i].x) < 1) { all[i].hits = 1; break } }";
    let once = loops(&format!("let i = 0\n{count}"));
    assert_eq!(once, 1);
    assert_eq!(loops(&format!("for (let i = 0; i < all.length; i++) {{ {count} }}")), 2 * (1 + LENGTHS.count()));
    // Here each round can find another length.
    assert_eq!(loops(&format!("for (let i = 0; i < all.length; i++) {{ {count}\nfew.push(1) }}")), 2);
}
