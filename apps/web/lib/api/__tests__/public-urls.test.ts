import { describe, expect, it } from "vitest";
import { publicThumbnailUrl } from "@/lib/api/endpoints";

describe("publicThumbnailUrl", () => {
  it("asks for the small thumbnail unless told otherwise", () => {
    expect(publicThumbnailUrl("tok")).toBe("/api/v1/public/tok/thumbnail");
    expect(publicThumbnailUrl("tok", "item-1", "k")).toBe(
      "/api/v1/public/tok/thumbnail?item=item-1&key=k",
    );
  });

  it("adds the size to whatever else the link carries", () => {
    expect(publicThumbnailUrl("tok", undefined, null, "large")).toBe(
      "/api/v1/public/tok/thumbnail?size=large",
    );
    expect(publicThumbnailUrl("tok", "item-1", "k", "large")).toBe(
      "/api/v1/public/tok/thumbnail?item=item-1&key=k&size=large",
    );
  });
});
