import { describe, expect, it } from "vitest";
import { parseAiSettings, parseAskAnswer, parseSearchResults } from "@/lib/api/types";

const photo = { id: "item-1", name: "IMG_0001.jpg", path: "trip/IMG_0001.jpg", kind: "file" };

describe("parseAskAnswer", () => {
  it("keeps what was understood beside the results, so a wrong reading is visible", () => {
    const answer = parseAskAnswer({
      understood: { words: "dog", kind: "photos", from: "2026-06-01", to: "2026-08-31" },
      results: [{ ...photo, matched: "objects", objects: ["dog"] }],
    });

    expect(answer?.understood).toEqual({
      words: "dog",
      kind: "photos",
      from: "2026-06-01",
      to: "2026-08-31",
    });
    expect(answer?.results).toHaveLength(1);
  });

  it("treats an unknown kind as any rather than trusting it", () => {
    const answer = parseAskAnswer({
      understood: { words: "", kind: "<script>", from: null, to: null },
      results: [],
    });
    expect(answer?.understood.kind).toBe("any");
    expect(answer?.understood.from).toBeNull();
  });

  it("refuses something that is not an answer", () => {
    expect(parseAskAnswer({ results: [] })).toBeUndefined();
    expect(parseAskAnswer(null)).toBeUndefined();
  });
});

describe("filter-only hits", () => {
  it("are reported as matching the filters, not the name", () => {
    const [hit] = parseSearchResults([{ ...photo, matched: "filters" }])!;
    expect(hit?.matched).toBe("filters");
  });
});

describe("parseAiSettings and the remote model", () => {
  it("reads who questions would go to, and whether the owner said yes", () => {
    const settings = parseAiSettings({
      profile: "text",
      remote_available: true,
      ask_remote: true,
      remote_provider: "Anthropic",
      remote_model: "claude-opus-5-5",
      remote_host: "api.anthropic.com",
    });

    expect(settings?.remoteAvailable).toBe(true);
    expect(settings?.askRemote).toBe(true);
    expect(settings?.remoteProvider).toBe("Anthropic");
    expect(settings?.remoteModel).toBe("claude-opus-5-5");
    expect(settings?.remoteHost).toBe("api.anthropic.com");
  });

  it("defaults to no remote model and no", () => {
    const settings = parseAiSettings({ profile: "off" });
    expect(settings?.remoteAvailable).toBe(false);
    expect(settings?.askRemote).toBe(false);
    expect(settings?.remoteHost).toBeNull();
  });
});
