import { describe, expect, it } from "vitest";
import { parseChangelog } from "./changelog";

describe("parseChangelog", () => {
  it("parses unreleased and dated releases with subsections and bullets", () => {
    const sample = `# Changelog

## [Unreleased]

### Added
- Feedback helper in Settings.

## [0.3.0-beta-1] - 2026-12-26

### Added
- Visual Data Screen Designer.
- Wellness Hub plugin.

### Fixed
- Pending sync count filter.
`;
    const parsed = parseChangelog(sample);
    expect(parsed).toHaveLength(2);
    expect(parsed[0]).toEqual({
      version: "Unreleased",
      date: "",
      sections: [{ heading: "Added", items: ["Feedback helper in Settings."] }],
    });
    expect(parsed[1].version).toBe("0.3.0-beta-1");
    expect(parsed[1].date).toBe("2026-12-26");
    expect(parsed[1].sections).toHaveLength(2);
    expect(parsed[1].sections[0].items).toHaveLength(2);
    expect(parsed[1].sections[1].heading).toBe("Fixed");
  });

  it("returns an empty list for empty input", () => {
    expect(parseChangelog("")).toEqual([]);
  });
});
