// Runs the browser build in Node: node node.cjs FOLDER, which wasm-bindgen --target nodejs made.
const said = require(require("path").resolve(process.argv[2], "built_test.js")).check();
console.log(said);
process.exit(said.startsWith("FAILED") ? 1 : 0);
