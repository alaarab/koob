#!/usr/bin/env node
// Runs the command that was built for this system.
const { spawn } = require("node:child_process");
const { chmodSync, existsSync } = require("node:fs");
const path = require("node:path");

const { name } = require("./package.json");
const system = `${process.platform}-${process.arch}`;
const file = path.join(__dirname, "bin", system, process.platform === "win32" ? `${name}.exe` : name);
if (!existsSync(file)) {
  console.error(`${name} isn't built for ${system}. With Rust, \`cargo install ${name}\` builds it here.`);
  process.exit(1);
}

let tried = false;
function start() {
  const child = spawn(file, process.argv.slice(2), { stdio: "inherit" });
  // Ctrl-C reaches both, and the command decides what it does.
  for (const s of ["SIGINT", "SIGTERM", "SIGHUP"]) process.on(s, () => child.kill(s));
  child.on("error", (e) => {
    if (e.code === "EACCES" && !tried) {
      tried = true;
      try {
        chmodSync(file, 0o755);
        return start();
      } catch {}
    }
    const old = process.platform === "linux" && e.code === "ENOENT";
    console.error(old ? `${name} needs a Linux with glibc, which Alpine doesn't have` : `could not run ${file}: ${e.message}`);
    process.exit(1);
  });
  child.on("exit", (code, signal) => {
    if (!signal) process.exit(code);
    process.removeAllListeners(signal);
    process.kill(process.pid, signal);
  });
}
start();
