export interface ChangelogRelease {
  version: string;
  date: string;
  sections: { heading: string; items: string[] }[];
}

export function parseChangelog(raw: string): ChangelogRelease[] {
  const releases: ChangelogRelease[] = [];
  let current: ChangelogRelease | null = null;
  let currentSection: { heading: string; items: string[] } | null = null;

  for (const rawLine of raw.split(/\r?\n/)) {
    const line = rawLine.trim();
    const versionMatch = /^## \[([^\]]+)\](?:\s*-\s*(.+))?$/.exec(line);
    if (versionMatch) {
      if (current) {
        if (currentSection && currentSection.items.length > 0) {
          current.sections.push(currentSection);
        }
        releases.push(current);
      }
      current = {
        version: versionMatch[1].trim(),
        date: (versionMatch[2] ?? "").trim(),
        sections: [],
      };
      currentSection = null;
      continue;
    }

    if (!current) continue;

    const sectionMatch = /^### (.+)$/.exec(line);
    if (sectionMatch) {
      if (currentSection && currentSection.items.length > 0) {
        current.sections.push(currentSection);
      }
      currentSection = { heading: sectionMatch[1].trim(), items: [] };
      continue;
    }

    const bulletMatch = /^-\s+(.+)$/.exec(line);
    if (bulletMatch) {
      if (!currentSection) {
        currentSection = { heading: "Changes", items: [] };
      }
      currentSection.items.push(bulletMatch[1].trim());
    }
  }

  if (current) {
    if (currentSection && currentSection.items.length > 0) {
      current.sections.push(currentSection);
    }
    releases.push(current);
  }

  return releases;
}
