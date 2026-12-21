import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const rootDir = path.resolve(__dirname, "..");

function parseArgs(argv) {
  let dryRun = false;
  let explicitTag = "";
  for (let i = 0; i < argv.length; i += 1) {
    if (argv[i] === "--dry-run") {
      dryRun = true;
    } else if (argv[i] === "--tag" && argv[i + 1]) {
      explicitTag = argv[i + 1];
      i += 1;
    }
  }
  return { dryRun, explicitTag };
}

function runGit(args) {
  try {
    return execFileSync("git", args, {
      cwd: rootDir,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "ignore"],
    }).trim();
  } catch {
    return "";
  }
}

function resolveCurrentTag(explicitTag) {
  if (explicitTag) return explicitTag;
  if (process.env.RELEASE_TAG) return process.env.RELEASE_TAG.trim();
  if (process.env.GITHUB_REF_NAME && process.env.GITHUB_REF_NAME.startsWith("v")) {
    return process.env.GITHUB_REF_NAME.trim();
  }
  const exact = runGit(["describe", "--tags", "--exact-match"]);
  if (exact) return exact;
  const pkg = JSON.parse(fs.readFileSync(path.join(rootDir, "package.json"), "utf8"));
  return `v${pkg.version}`;
}

function findPreviousTag(currentTag) {
  const tagsRaw = runGit(["tag", "--list", "v*", "--sort=-v:refname"]);
  if (!tagsRaw) return "";
  const tags = tagsRaw
    .split(/\r?\n/)
    .map((t) => t.trim())
    .filter(Boolean);
  const idx = tags.indexOf(currentTag);
  if (idx >= 0 && idx + 1 < tags.length) {
    return tags[idx + 1];
  }
  return tags.find((t) => t !== currentTag) || "";
}

function extractReadmeHighlights(tag) {
  const readmePath = path.join(rootDir, "README.md");
  if (!fs.existsSync(readmePath)) return "";
  const lines = fs.readFileSync(readmePath, "utf8").split(/\r?\n/);
  const needle = `(${tag})`;
  const startIdx = lines.findIndex((line) => line.includes(needle));
  if (startIdx < 0) return "";

  const collected = [lines[startIdx].trim()];
  const baseIndent = lines[startIdx].search(/\S/);
  for (let i = startIdx + 1; i < lines.length; i += 1) {
    const line = lines[i];
    if (!line.trim()) break;
    const indent = line.search(/\S/);
    if (indent <= baseIndent && line.trim().startsWith("-")) break;
    if (line.trim().startsWith("##")) break;
    collected.push(line.trim());
  }
  return collected.join("\n");
}

function buildCommitChangelog(currentTag, prevTag) {
  const range = prevTag ? `${prevTag}..${currentTag}` : `${currentTag}`;
  const args = prevTag
    ? ["log", range, "--no-merges", "--pretty=format:- %s (`%h`)"]
    : ["log", "-n", "10", currentTag, "--no-merges", "--pretty=format:- %s (`%h`)"];
  const out = runGit(args);
  if (out) return out;
  return runGit(["log", "-n", "5", "--no-merges", "--pretty=format:- %s (`%h`)"]);
}

function truncate(text, maxLen) {
  if (text.length <= maxLen) return text;
  return `${text.slice(0, maxLen - 20).trimEnd()}\n… *(truncated)*`;
}

export function buildDiscordPayload({ tag, repo }) {
  const ver = tag.replace(/^v/i, "");
  const prevTag = findPreviousTag(tag);
  const highlights = extractReadmeHighlights(tag);
  const commits = buildCommitChangelog(tag, prevTag);
  const releaseUrl = `https://github.com/${repo}/releases/tag/${tag}`;
  const dlBase = `https://github.com/${repo}/releases/download/${tag}`;

  const sections = [];
  if (highlights) {
    sections.push(`**Highlights**\n${highlights}`);
  }
  if (commits) {
    const header = prevTag ? `**Commits since \`${prevTag}\`**` : "**Changes**";
    sections.push(`${header}\n${commits}`);
  }
  if (sections.length === 0) {
    sections.push(`Open Skydive **${tag}** has been published with Windows x64 and Linux x64 builds.`);
  }

  const description = truncate(sections.join("\n\n"), 3600);

  return {
    username: "Open Skydive Releases",
    content: `@everyone 🚀 **Open Skydive ${tag} is now available!**`,
    allowed_mentions: {
      parse: ["everyone"],
    },
    embeds: [
      {
        title: `Open Skydive ${tag} — Release Notes & Downloads`,
        url: releaseUrl,
        color: 0x38bdf8,
        description,
        fields: [
          {
            name: "🪟 Windows x64 (GUI + skydive CLI)",
            value: [
              `• [NSIS Installer (.exe)](${dlBase}/Open-Skydive_${ver}_x64-setup.exe)`,
              `• [MSI Installer (.msi)](${dlBase}/Open-Skydive_${ver}_x64_en-US.msi)`,
              `• [Standalone CLI (.exe)](${dlBase}/skydive-${ver}-windows-x64.exe)`,
            ].join("\n"),
            inline: true,
          },
          {
            name: "🐧 Linux x64 (GUI + skydive CLI)",
            value: [
              `• [Debian / Ubuntu (.deb)](${dlBase}/open-skydive_${ver}_amd64.deb)`,
              `• [Fedora / RHEL (.rpm)](${dlBase}/open-skydive-${ver}-1.x86_64.rpm)`,
              `• [AppImage](${dlBase}/Open-Skydive_${ver}_amd64.AppImage) • [CLI](${dlBase}/skydive-${ver}-linux-x64)`,
            ].join("\n"),
            inline: true,
          },
          {
            name: "🔗 Release & Verification",
            value: `[Full GitHub Release Page](${releaseUrl}) • [SHA256SUMS.txt](${dlBase}/SHA256SUMS.txt)`,
            inline: false,
          },
        ],
        footer: {
          text: "Open Skydive • Independent Open-Source AI Desktop Agent (MIT)",
        },
        timestamp: new Date().toISOString(),
      },
    ],
  };
}

async function main() {
  const { dryRun, explicitTag } = parseArgs(process.argv.slice(2));
  const tag = resolveCurrentTag(explicitTag);
  const repo = process.env.GITHUB_REPOSITORY || "Jihoo125/skydive";
  const payload = buildDiscordPayload({ tag, repo });

  if (dryRun) {
    console.log(JSON.stringify(payload, null, 2));
    return;
  }

  const webhookUrl = (process.env.DISCORD_WEBHOOK_URL || "").trim();
  if (!webhookUrl) {
    console.log("[discord-notify] DISCORD_WEBHOOK_URL secret is not configured; skipping notification.");
    return;
  }

  if (
    !webhookUrl.startsWith("https://discord.com/api/webhooks/") &&
    !webhookUrl.startsWith("https://discordapp.com/api/webhooks/")
  ) {
    throw new Error("DISCORD_WEBHOOK_URL must be a valid https://discord.com/api/webhooks/... URL");
  }

  const res = await fetch(webhookUrl, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(payload),
  });

  if (!res.ok) {
    const body = await res.text().catch(() => "");
    throw new Error(`Discord webhook request failed (HTTP ${res.status}): ${body.slice(0, 300)}`);
  }

  console.log(`[discord-notify] Announced Open Skydive ${tag} to Discord successfully (HTTP ${res.status}).`);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((err) => {
    console.error(`[discord-notify] ${err instanceof Error ? err.message : String(err)}`);
    process.exit(1);
  });
}
