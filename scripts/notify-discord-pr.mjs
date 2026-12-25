import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const VALID_WEBHOOK_HOSTS = new Set(["discord.com", "discordapp.com"]);

export function isValidDiscordWebhookUrl(raw) {
  if (typeof raw !== "string") return false;
  const trimmed = raw.trim();
  if (!trimmed) return false;
  try {
    const parsed = new URL(trimmed);
    return (
      parsed.protocol === "https:" &&
      VALID_WEBHOOK_HOSTS.has(parsed.hostname.toLowerCase()) &&
      parsed.pathname.startsWith("/api/webhooks/") &&
      parsed.pathname.length > "/api/webhooks/".length
    );
  } catch {
    return false;
  }
}

function truncateText(text, maxLen) {
  if (text.length <= maxLen) return text;
  return `${text.slice(0, maxLen).replace(/\n+$/, "")}…`;
}

export function buildDiscordPrPayload({ action, pullRequest }) {
  const pr = pullRequest || {};
  const normalizedAction = String(action || "opened").trim();

  let status;
  if (normalizedAction === "opened") {
    status = "Opened";
  } else if (normalizedAction === "reopened") {
    status = "Reopened";
  } else if (normalizedAction === "ready_for_review") {
    status = "Ready for Review";
  } else if (normalizedAction === "closed") {
    status = pr.merged === true ? "Merged" : "Closed";
  } else {
    status = normalizedAction;
  }

  let color = 3718648;
  if (status === "Merged") color = 9133302;
  else if (status === "Closed") color = 15680580;
  else if (status === "Ready for Review") color = 2278750;
  else if (status === "Reopened") color = 16096779;

  const rawBody = typeof pr.body === "string" ? pr.body : "";
  const cleanedBody = rawBody
    .replace(/\r\n/g, "\n")
    .replace(/[ \t]+/g, " ")
    .trim();
  const body = cleanedBody.length > 0 ? truncateText(cleanedBody, 300) : "No description provided.";

  const draftSuffix = pr.draft === true ? " (Draft)" : "";
  const headRef =
    pr.head?.repo?.fork === true
      ? pr.head?.label || pr.head?.ref || "fork"
      : pr.head?.ref || "unknown";
  const baseRef = pr.base?.ref || "main";
  const branch = truncateText(`${headRef} → ${baseRef}`, 300);

  const number = pr.number ?? 0;
  const rawTitle = String(pr.title || "Untitled Pull Request").replace(/[\r\n]+/g, " ").trim();
  const title = `#${number} ${truncateText(rawTitle, 220)}`;
  const htmlUrl = typeof pr.html_url === "string" ? pr.html_url : "https://github.com/Jihoo125/skydive/pulls";
  const author = pr.user?.login || "unknown";

  return {
    username: "Open Skydive PRs",
    allowed_mentions: { parse: [] },
    embeds: [
      {
        title,
        url: htmlUrl,
        color,
        description: body,
        fields: [
          { name: "📌 Status", value: `${status}${draftSuffix}`, inline: true },
          { name: "👤 Author", value: `[${author}](https://github.com/${author})`, inline: true },
          { name: "🌿 Branch", value: branch, inline: true },
          { name: "🔗 Pull Request", value: `[#${number}](${htmlUrl})`, inline: false },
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
  const dryRun = process.argv.includes("--dry-run");
  const webhookUrl = (process.env.DISCORD_PR_WEBHOOK_URL || "").trim();
  const eventPath = process.env.GITHUB_EVENT_PATH || "";
  const eventAction = process.env.GITHUB_EVENT_ACTION || "opened";

  let eventData = null;
  if (eventPath && fs.existsSync(eventPath)) {
    eventData = JSON.parse(fs.readFileSync(eventPath, "utf8"));
  } else if (dryRun) {
    eventData = {
      action: eventAction,
      pull_request: {
        number: 6,
        title: "Add Discord notification workflow for PR events",
        body: "Dry-run PR notification preview.",
        html_url: "https://github.com/Jihoo125/skydive/pull/6",
        draft: false,
        merged: false,
        user: { login: "Jihoo125" },
        head: { ref: "pr-discord-notis", repo: { fork: false } },
        base: { ref: "main" },
      },
    };
  } else {
    console.error("[discord-pr-notify] GITHUB_EVENT_PATH is missing or unreadable.");
    process.exit(1);
  }

  if (!eventData?.pull_request) {
    console.log("[discord-pr-notify] Event payload has no pull_request object; skipping.");
    return;
  }

  const payload = buildDiscordPrPayload({
    action: eventData.action || eventAction,
    pullRequest: eventData.pull_request,
  });

  if (dryRun) {
    console.log(JSON.stringify(payload, null, 2));
    return;
  }

  // Fork PRs and Dependabot PRs do not receive repository secrets; skip cleanly.
  if (!webhookUrl) {
    console.log(
      "[discord-pr-notify] DISCORD_PR_WEBHOOK_URL secret is not configured; skipping notification."
    );
    return;
  }

  if (!isValidDiscordWebhookUrl(webhookUrl)) {
    console.error(
      "[discord-pr-notify] DISCORD_PR_WEBHOOK_URL is not a valid https://discord.com/api/webhooks/... URL."
    );
    process.exit(1);
  }

  const res = await fetch(webhookUrl, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(payload),
  });

  if (!res.ok) {
    const errText = (await res.text().catch(() => "")).slice(0, 300);
    console.error(
      `[discord-pr-notify] Discord webhook request failed (HTTP ${res.status}): ${errText}`
    );
    process.exit(1);
  }

  console.log(
    `[discord-pr-notify] Sent notification for PR #${eventData.pull_request.number} (${eventData.action || eventAction}, HTTP ${res.status}).`
  );
}

const isEntrypoint =
  process.argv[1] &&
  path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));

if (isEntrypoint) {
  main().catch((err) => {
    console.error(`[discord-pr-notify] Unexpected error: ${err?.message || err}`);
    process.exit(1);
  });
}
