import { renameSync } from "node:fs";

// Windows refuses to replace a file while another program has it open, and the server under test
// reads its source after each save. Try again for up to two seconds, as an editor does.
export function replaceFile(from, to) {
  for (let left = 100; ; left--) {
    try {
      return renameSync(from, to);
    } catch (error) {
      const busy = process.platform === "win32" && ["EPERM", "EACCES", "EBUSY"].includes(error.code);
      if (!busy || !left) throw error;
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 20);
    }
  }
}
