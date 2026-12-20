import { execFileSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const rootDir = path.resolve(__dirname, "..");
const srcTauriDir = path.join(rootDir, "src-tauri");

console.log("[build-cli] Compiling skydive CLI release binary...");
execFileSync(
  "cargo",
  ["build", "--release", "--manifest-path", path.join(srcTauriDir, "Cargo.toml"), "--bin", "skydive"],
  { stdio: "inherit", cwd: rootDir }
);
console.log("[build-cli] Built skydive CLI binary cleanly.");
