// @vitest-environment node
import { describe, expect, it } from "vitest";
import fs from "node:fs";
import path from "node:path";
import { buildDiscordPayload } from "../../scripts/notify-discord-release.mjs";
import {
  buildDiscordPrPayload,
  isValidDiscordWebhookUrl,
} from "../../scripts/notify-discord-pr.mjs";

describe("Discord Release Notifier", () => {
  it("builds a valid @everyone release embed with changelog and Windows/Linux download links without hardcoded secrets", () => {
    const scriptPath = path.resolve(process.cwd(), "scripts", "notify-discord-release.mjs");
    const source = fs.readFileSync(scriptPath, "utf8");

    // Security invariant: never hardcode a Discord webhook token in source control
    expect(source).not.toMatch(/discord\.com\/api\/webhooks\/\d+\/[A-Za-z0-9_-]{20,}/);

    const payload = buildDiscordPayload({
      tag: "v0.7.0",
      repo: "Jihoo125/skydive",
    });

    expect(payload.content).toContain("@everyone");
    expect(payload.content).toContain("v0.7.0");
    expect(payload.allowed_mentions.parse).toContain("everyone");
    expect(payload.embeds).toHaveLength(1);

    const embed = payload.embeds[0];
    expect(embed.title).toContain("v0.7.0");
    expect(embed.url).toBe("https://github.com/Jihoo125/skydive/releases/tag/v0.7.0");
    expect(embed.description).toContain("v0.7.0");

    const fieldsText = embed.fields.map((f) => `${f.name}\n${f.value}`).join("\n");
    expect(fieldsText).toContain("Open-Skydive_0.7.0_x64-setup.exe");
    expect(fieldsText).toContain("Open-Skydive_0.7.0_x64_en-US.msi");
    expect(fieldsText).toContain("skydive-0.7.0-windows-x64.exe");
    expect(fieldsText).toContain("open-skydive_0.7.0_amd64.deb");
    expect(fieldsText).toContain("open-skydive-0.7.0-1.x86_64.rpm");
    expect(fieldsText).toContain("Open-Skydive_0.7.0_amd64.AppImage");
    expect(fieldsText).toContain("skydive-0.7.0-linux-x64");
    expect(fieldsText).toContain("SHA256SUMS.txt");
  });

  it("builds valid Discord PR notifications without hardcoded secrets and validates webhook URLs", () => {
    const prScriptPath = path.resolve(process.cwd(), "scripts", "notify-discord-pr.mjs");
    const prSource = fs.readFileSync(prScriptPath, "utf8");
    expect(prSource).not.toMatch(/discord\.com\/api\/webhooks\/\d+\/[A-Za-z0-9_-]{20,}/);

    expect(isValidDiscordWebhookUrl("https://discord.com/api/webhooks/123/abc")).toBe(true);
    expect(isValidDiscordWebhookUrl("https://discordapp.com/api/webhooks/123/abc\n")).toBe(true);
    expect(isValidDiscordWebhookUrl("http://discord.com/api/webhooks/123/abc")).toBe(false);
    expect(isValidDiscordWebhookUrl("https://evil.example/api/webhooks/123/abc")).toBe(false);
    expect(isValidDiscordWebhookUrl("")).toBe(false);

    const merged = buildDiscordPrPayload({
      action: "closed",
      pullRequest: {
        number: 6,
        title: "Add Discord PR workflow",
        body: "Line one\r\nLine two",
        html_url: "https://github.com/Jihoo125/skydive/pull/6",
        draft: false,
        merged: true,
        user: { login: "Jihoo125" },
        head: { ref: "pr-discord-notis", repo: { fork: false } },
        base: { ref: "main" },
      },
    });
    expect(merged.allowed_mentions.parse).toEqual([]);
    expect(merged.embeds[0].title).toBe("#6 Add Discord PR workflow");
    expect(merged.embeds[0].color).toBe(9133302);
    expect(merged.embeds[0].fields[0].value).toBe("Merged");
    expect(merged.embeds[0].fields[2].value).toBe("pr-discord-notis → main");

    const draftFork = buildDiscordPrPayload({
      action: "opened",
      pullRequest: {
        number: 99,
        title: "Fork fix",
        body: "",
        html_url: "https://github.com/Jihoo125/skydive/pull/99",
        draft: true,
        merged: false,
        user: { login: "contributor" },
        head: { ref: "patch-1", label: "contributor:patch-1", repo: { fork: true } },
        base: { ref: "main" },
      },
    });
    expect(draftFork.embeds[0].description).toBe("No description provided.");
    expect(draftFork.embeds[0].fields[0].value).toBe("Opened (Draft)");
    expect(draftFork.embeds[0].fields[2].value).toBe("contributor:patch-1 → main");
  });
});
