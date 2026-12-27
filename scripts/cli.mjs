import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const rootDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const webDir = path.join(rootDir, "web");
const isWin = process.platform === "win32";
const home = os.homedir();

function buildEnv() {
  const sep = path.delimiter;
  const extraPaths = [
    path.join(home, ".local", "share", "mise", "shims"),
    path.join(home, ".cargo", "bin"),
    path.join(home, ".local", "bin"),
  ].filter((p) => fs.existsSync(p));

  const currentPath = process.env.PATH || "";
  const mergedPath = [...extraPaths, currentPath].filter(Boolean).join(sep);
  const env = { ...process.env, PATH: mergedPath };

  if (!isWin && !env.CC && !env.CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER) {
    const hasSysCc = hasCommand("cc", env) || hasCommand("gcc", env) || hasCommand("clang", env);
    if (!hasSysCc && hasCommand("zig", env)) {
      const wrapperDir = path.join(os.tmpdir(), "astro-studio-cc");
      const wrapperPath = path.join(wrapperDir, "zig-cc.sh");
      fs.mkdirSync(wrapperDir, { recursive: true });
      fs.writeFileSync(wrapperPath, '#!/bin/sh\nexec zig cc "$@"\n', { mode: 0o755 });
      env.CC = wrapperPath;
      env.CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER = wrapperPath;
    }
  }
  return env;
}

function hasCommand(cmd, env) {
  const probe = spawnSync(isWin ? "where" : "which", [cmd], {
    env,
    stdio: "ignore",
  });
  return probe.status === 0;
}

function run(cmd, args, opts = {}) {
  const env = opts.env ?? buildEnv();
  const res = spawnSync(cmd, args, {
    cwd: opts.cwd ?? rootDir,
    env,
    stdio: "inherit",
    shell: isWin,
  });
  if (res.error) {
    console.error(`Failed to run "${cmd} ${args.join(" ")}": ${res.error.message}`);
    process.exit(1);
  }
  if ((res.status ?? 1) !== 0) {
    process.exit(res.status ?? 1);
  }
}

function checkRustToolchain(env, { failOnMissing = true } = {}) {
  const missing = [];
  if (!hasCommand("cargo", env)) {
    missing.push("cargo (install Rust via https://rustup.rs)");
  }
  if (!hasCommand("trunk", env)) {
    missing.push("trunk (install via: cargo install --locked trunk)");
  }
  if (hasCommand("rustup", env)) {
    const targets = spawnSync("rustup", ["target", "list", "--installed"], {
      env,
      encoding: "utf8",
    });
    if (targets.status === 0 && !targets.stdout.includes("wasm32-unknown-unknown")) {
      missing.push("wasm32-unknown-unknown (install via: rustup target add wasm32-unknown-unknown)");
    }
  }
  if (missing.length > 0) {
    const header = failOnMissing ? "Missing required build tools:" : "Note — additional tools needed to build/run WASM:";
    console.error(`\n${header}`);
    for (const item of missing) {
      console.error(`  - ${item}`);
    }
    if (failOnMissing) {
      process.exit(1);
    }
  }
}

function install(env) {
  run("npm", ["--prefix", "web", "install"], { env });
  checkRustToolchain(env, { failOnMissing: false });
}

function build(env) {
  checkRustToolchain(env);
  run("trunk", ["build", "--release"], { env });
  fs.rmSync(path.join(webDir, "dist", ".trunk-lock"), { force: true });
  run("npm", ["--prefix", "web", "run", "types"], { env });
  run("npm", ["--prefix", "web", "run", "typecheck"], { env });
}

function dev(env) {
  checkRustToolchain(env);
  run("trunk", ["build"], { env });
  fs.rmSync(path.join(webDir, "dist", ".trunk-lock"), { force: true });
  run("npm", ["--prefix", "web", "run", "dev"], { env });
}

function test(env) {
  if (!hasCommand("cargo", env)) {
    console.error("Missing required tool: cargo (install Rust via https://rustup.rs)");
    process.exit(1);
  }
  run("cargo", ["test", "-p", "astro-core", "-p", "astro-io", "-p", "astro-ai"], { env });
  run("cargo", ["test", "-p", "astro-web", "--bins", "storage::tests"], { env });
  run("npm", ["--prefix", "web", "run", "test:tools-data"], { env });
}

function lint(env) {
  checkRustToolchain(env);
  run("cargo", ["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"], { env });
  run(
    "cargo",
    ["clippy", "--target", "wasm32-unknown-unknown", "--workspace", "--all-targets", "--", "-D", "warnings"],
    { env },
  );
  run("npm", ["--prefix", "web", "run", "typecheck"], { env });
}

const command = process.argv[2];
const env = buildEnv();

switch (command) {
  case "install":
    install(env);
    break;
  case "build":
    build(env);
    break;
  case "dev":
    dev(env);
    break;
  case "test":
    test(env);
    break;
  case "lint":
    lint(env);
    break;
  case "deploy":
    build(env);
    run("npm", ["--prefix", "web", "run", "deploy"], { env });
    break;
  case "deploy:dry-run":
    build(env);
    run("npm", ["--prefix", "web", "run", "deploy:dry-run"], { env });
    break;
  default:
    console.error(`Unknown command: ${command ?? "(none)"}. Use: install, build, dev, test, lint, deploy, deploy:dry-run`);
    process.exit(1);
}
