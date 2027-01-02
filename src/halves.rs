//! `let dx = left ? -2 : 2` is a whole number that is only ever used in sums with fractions. This keeps it as a fraction
//! from the start, so nothing has to be converted each time. Every number here is a constant that a fraction holds exactly.
use super::*;

const EXACT: i64 = 1 << 53;

pub(super) fn constants(b: &mut Body) {
    let count = b.regs.len();
    let (mut writes, mut value) = (vec![0u32; count], vec![None; count]);
    writes[..b.params].fill(1);
    each(&b.code, &mut |i| {
        registers(&mut crate::cores::shallow(i), &mut |r, write| writes[*r as usize] += write as u32);
        if let Inst::Int(r, n) = i {
            value[*r as usize] = Some(*n).filter(|n| n.abs() <= EXACT);
        }
    });
    let constant = |r: R| value[r as usize].filter(|_| writes[r as usize] == 1);
    // Those that may become fractions: written more than once, and only with what is one or a constant.
    let mut fits: Vec<bool> = (0..count).map(|r| r >= b.params && !b.regs[r] && writes[r] > 1).collect();
    let mut converted = vec![false; count];
    loop {
        let mut changed = false;
        each(&b.code, &mut |i| {
            let mut no = |fits: &mut [bool], r: R| changed |= std::mem::replace(&mut fits[r as usize], false);
            match i {
                Inst::Copy(r, a) => match (fits[*r as usize], fits[*a as usize]) {
                    (true, false) if constant(*a).is_none() => no(&mut fits, *r),
                    (false, true) => no(&mut fits, *a),
                    _ => {}
                },
                Inst::Un(Un::ToFloat, _, a) => converted[*a as usize] = true,
                Inst::Int(r, n) if n.abs() <= EXACT && fits[*r as usize] => {}
                _ => registers(&mut crate::cores::shallow(i), &mut |r, _| no(&mut fits, *r)),
            }
        });
        if !changed { break; }
    }
    if !(0..count).any(|r| fits[r] && converted[r]) {
        return;
    }
    fn change(code: &mut [Inst], fits: &[bool], constant: &impl Fn(R) -> Option<i64>) {
        for i in code {
            match i {
                Inst::Copy(r, a) if fits[*r as usize] && !fits[*a as usize] => *i = Inst::Float(*r, constant(*a).unwrap() as f64),
                Inst::Int(r, n) if fits[*r as usize] => *i = Inst::Float(*r, *n as f64),
                Inst::Un(Un::ToFloat, r, a) if fits[*a as usize] => *i = Inst::Copy(*r, *a),
                Inst::If(_, yes, no) => [yes, no].into_iter().for_each(|arm| change(arm, fits, constant)),
                Inst::Loop(rounds, _) => change(rounds, fits, constant),
                _ => {}
            }
        }
    }
    change(&mut b.code, &fits, &constant);
    for (float, fits) in b.regs.iter_mut().zip(fits) {
        *float |= fits;
    }
}

#[test]
fn a_whole_number_for_fractions_is_one_from_the_start() {
    let conversions = |last: &str| {
        let mut project = crate::project::Project::open("", false);
        project.add("go", &format!("function go(ref xs: number[], left: int) {{
            for (let i = 0; i < xs.length; i++) {{\n let d = i % 7 < left ? 2 : -2\n if (xs[i] > 5) d = 0\n {last} }}
        }}"));
        let mut n = 0;
        project.checked(|p| {
            let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == "go").unwrap();
            let b = crate::ir::Lower::func(p, &mut Default::default(), i);
            let (bodies, _) = program(p, &mut Default::default(), &[i], vec![b], &mut [], |_| true, true);
            bodies.iter().for_each(|b| each(&b.code, &mut |i| n += matches!(i, Inst::Un(Un::ToFloat, ..)) as usize));
        }).unwrap();
        n
    };
    let plain = conversions("xs[i] += d * 0.5");
    // Where it is also an index or a whole number, it stays one.
    assert!(conversions("xs[i] += d * 0.5\n xs[i] += i + d") > plain);
}
