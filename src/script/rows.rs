//! A rule with read-only access to two Rust slices during one call.
use super::*;
use crate::Row;
use std::marker::PhantomData;
use std::path::Path;

enum Machine {
    #[cfg(live)]
    Live(jit::Code),
    Built(&'static [u32]),
}

/// A rule `function pick(rows: Unit[], near: int[], i: int): int`.
/// Rust owns the records and index windows. Only the integer answers leave
/// the call. The two lists support length, indexing and read-only iteration.
pub struct RowRule<T: Row> {
    heap: Arc<Heap>,
    machine: Option<Machine>,
    call: Call,
    file: PathBuf,
    row: PhantomData<fn(T) -> T>,
    /// Step limit per invocation, including when called in a batch.
    pub limit: i64,
}

// The machine code is immutable. The heap is locked while it runs. No T
// or pointer to T is stored in the handle.
unsafe impl<T: Row> Send for RowRule<T> {}
unsafe impl<T: Row> Sync for RowRule<T> {}

impl<T: Row> Drop for RowRule<T> {
    fn drop(&mut self) {
        #[cfg(live)]
        if let Some(Machine::Live(code)) = self.machine.take() { code.free(); }
    }
}

impl<T: Row> RowRule<T> {
    /// Compile a trusted rule file with the declaration derived from T.
    /// Recompile after a save and replace the previous handle on success.
    pub fn load(path: impl AsRef<Path>, name: &str) -> Result<Self, String> {
        #[cfg(live)]
        {
            START.call_once(jit::init_script);
            let path = path.as_ref();
            roomy(|| {
                let heap = Heap::new()?;
                crate::kernel::compile::<T, _>(path, name, |p, kernel| {
                    let embed = jit::Embed { run: heap.run, given: HashMap::new(), kernel: Some(kernel) };
                    let code = jit::compile(p, &[], &[], true, Some(embed));
                    let call = code.call(0);
                    Self { heap, machine: Some(Machine::Live(code)), call, file: path.into(), row: PhantomData, limit: LIMIT }
                })
            })
        }
        #[cfg(not(live))]
        {
            let _ = (path, name);
            Err("this program can only run rules built into it".into())
        }
    }

    /// Call once per window. Window i and the number i go to invocation i.
    /// Every invocation sees the same records. Stops at the first error,
    /// leaving the successful prefix in out.
    pub fn call<const K: usize>(&self, rows: &[T], windows: &[[i64; K]], out: &mut [i64]) -> Result<(), String> {
        if windows.len() != out.len() { return Err("need one answer per index window".into()) }
        self.run(rows, windows.as_flattened(), K, 0, out)
    }

    /// Run one invocation, including with a variable length window.
    pub fn one(&self, rows: &[T], indices: &[i64], i: i64) -> Result<i64, String> {
        let mut answer = [0];
        self.run(rows, indices, indices.len(), i, &mut answer)?;
        Ok(answer[0])
    }

    fn run(&self, rows: &[T], indices: &[i64], width: usize, first: i64, out: &mut [i64]) -> Result<(), String> {
        extern "C" {
            fn jit_borrow(call: Call, steps: i64, rows: *const u8, len: usize, indices: *const i64, width: usize,
                          first: i64, output: *mut i64, count: usize, item: *mut usize, report: *mut Report) -> i32;
        }
        if out.is_empty() { return Ok(()) }
        // The optimizer bounds lengths by this even with 64-bit indices.
        if rows.len() as u64 > 1 << 48 || width as u64 > 1 << 48 {
            return Err("slice is too long".into());
        }
        let _heap = self.heap.lock();
        let mut report = Report::empty();
        let mut item = 0;
        // Both callers supply exactly width * out.len() indices. The generated
        // code can only read checked fields. jit_borrow is synchronous and
        // builds its descriptors on the C stack inside the failure guard.
        let error = unsafe {
            jit_borrow(self.call, self.limit, rows.as_ptr().cast(), rows.len(), indices.as_ptr(), width,
                       first, out.as_mut_ptr(), out.len(), &mut item, &mut report)
        };
        if error == 0 { return Ok(()) }
        let line = match self.machine.as_ref().unwrap() {
            #[cfg(live)]
            Machine::Live(code) => code.place(&report).map(|(_, line)| line),
            Machine::Built(lines) => lines.get(report.loc as usize).copied(),
        };
        let why = report.why();
        unsafe { jit_sweep() };
        Err(format!("batch item {item}: {}:{}: {why}", self.file.display(), line.unwrap_or(0)))
    }
}
