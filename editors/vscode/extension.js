// Starts `editor`, the compiler's language server, which does all of the work.
const { workspace } = require("vscode");
const { LanguageClient } = require("vscode-languageclient/node");

let client;
exports.activate = async () => {
  const command = workspace.getConfiguration("koob").get("path");
  client = new LanguageClient("koob", "Koob", { command, args: ["editor"] }, {
    documentSelector: [{ scheme: "file", language: "koob" }],
    synchronize: { fileEvents: workspace.createFileSystemWatcher("**/*.koob") },
  });
  await client.start();
};
exports.deactivate = () => client?.stop();
