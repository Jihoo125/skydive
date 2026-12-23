// @vitest-environment node
import { describe, expect, it } from "vitest";
import fs from "node:fs";
import path from "node:path";
import { buildDiscordPayload } from "../../scripts/notify-discord-release.mjs";

describe("Discord Release Notifier", () => {
  it("builds a valid @everyone release embed with changelog and Windows/Linux download links without hardcoded secrets", () => {
    const scriptPath = path.resolve(process.cwd(), "scripts", "notify-discord-release.mjs");
    const source = fs.readFileSync(scriptPath, "utf8");

    // Security invariant: never hardcode a Discord webhook token in source control
    expect(source).not.toMatch(/discord\.com\/api\/webhooks\/\d+\/[A-Za-z0-9_-]{20,}/);

    const payload = buildDiscordPayload({
      tag: "v0.5.12",
      repo: "Jihoo125/skydive",
    });

    expect(payload.content).toContain("@everyone");
    expect(payload.content).toContain("v0.5.12");
    expect(payload.allowed_mentions.parse).toContain("everyone");
    expect(payload.embeds).toHaveLength(1);

    const embed = payload.embeds[0];
    expect(embed.title).toContain("v0.5.12");
    expect(embed.url).toBe("https://github.com/Jihoo125/skydive/releases/tag/v0.5.12");
    expect(embed.description).toContain("v0.5.12");

    const fieldsText = embed.fields.map((f) => `${f.name}\n${f.value}`).join("\n");
    expect(fieldsText).toContain("Open-Skydive_0.5.12_x64-setup.exe");
    expect(fieldsText).toContain("Open-Skydive_0.5.12_x64_en-US.msi");
    expect(fieldsText).toContain("skydive-0.5.12-windows-x64.exe");
    expect(fieldsText).toContain("open-skydive_0.5.12_amd64.deb");
    expect(fieldsText).toContain("open-skydive-0.5.12-1.x86_64.rpm");
    expect(fieldsText).toContain("Open-Skydive_0.5.12_amd64.AppImage");
    expect(fieldsText).toContain("skydive-0.5.12-linux-x64");
    expect(fieldsText).toContain("SHA256SUMS.txt");
  });
});
