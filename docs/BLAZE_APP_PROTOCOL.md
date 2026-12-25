# Blaze Companion Protocol (v1)

A lightweight, zero-firmware-change, declarative specification that lets any UNA Watch utility or activity app export live KPIs and long-term history directly into **Blaze** over USB Mass Storage or BLE FTS (`0xFEBB`).

## Directory Layout on Watch

Every participating app lives in its own folder under `/Apps/<AppDir>/` and exposes up to three hooks:

1. **`blaze_manifest.json`** (required, <= `32 KB`, pure ASCII)
   - Self-describing schema declaring app identity, streams, and built-in Blaze dashboard widgets.
   - Recommended: embed `Resources/blaze-manifest.json` into the `.uapp` via `una-app-kit`'s `una_kit_generate_blaze_manifest_header(...)` and call `UnaKit::BlazeBridge::ensureManifest(...)` at startup so App Store installs work identically to USB sideloads.
2. **Append-only `.jsonl` streams** (optional, <= `32 KB` active file on-watch + `.prev.jsonl` rotation)
   - One compact JSON object per line (<= `4 KB` per line).
   - When the active file reaches the cap, `BlazeBridge::appendJsonLine(...)` rotates `foo.jsonl` -> `foo.prev.jsonl` and starts fresh. Flash usage is strictly bounded even if the user never syncs.
   - Blaze ingests `<stem>.prev.jsonl` first, then `<file>.jsonl`, deduplicating by `(app_id, stream_id, key_field)`.
3. **Snapshot JSON** (optional, <= `64 KB`)
   - Either a local JSON file (e.g. `blaze_state.json`) or a shared Glance state file at `../SharedData/<single_name>.json`.

## Security & Size Limits

Blaze enforces strict validation before storing or rendering any watch app data:

| Limit | Value |
|---|---|
| `blaze_manifest.json` max size | `32 KB` |
| Snapshot JSON max size | `64 KB` |
| Single `.jsonl` stream file max size | `2 MB` |
| Single JSONL line max size | `4 KB` |
| Max JSONL lines per stream per sync | `50,000` |
| Max streams per manifest | `8` |
| Max widgets per manifest | `24` |

Path traversal rules:
- Rejects leading `/`, backslashes (`\`), NUL bytes, empty segments, `.` and `..`.
- The **only** permitted parent reference is exact `../SharedData/<safe_single_name>.json`, which resolves to `/Apps/SharedData/<safe_single_name>.json`.
- All other stream paths resolve strictly inside `/Apps/<AppDir>/`.

No arbitrary code, HTML, or scripts are ever executed from a watch app manifest. Exports neutralize spreadsheet formula injection (`=`, `+`, `-`, `@`, `\t`, `\r` prefixes escaped with `'`).

## Supported Widget Types (`schema_version: 1`)

| Widget `type` | Purpose | Key Fields |
|---|---|---|
| `kpi_row` | Hero KPI cards from latest snapshot or stream record | `items[]` (`label`, `stream`, `field`, `format`, `unit`, `labels`, `color`) |
| `line_chart` | Multi-series trend line chart (supports dashed baselines) | `title`, `stream`, `x_field`, `series[]` (`field`, `label`, `color`, `dashed`) |
| `bar_chart` | Daily/weekly bars (supports stacked bars) | `title`, `stream`, `x_field`, `stacked`, `series[]` |
| `state_strip` | Intraday colored state timeline + overlaid value curve with day selector | `title`, `stream`, `ts_field`, `value_field`, `state_field`, `states[]` |
| `quadrant` | 2x2 scatter trajectory plot | `title`, `stream`, `x_field`, `y_field`, `x_label`, `y_label`, `x_mid`, `y_mid`, `labels` |
| `calendar_heatmap` | Daily intensity grid | `title`, `stream`, `day_field`, `value_field`, `color` |
| `table` | Sortable history log with CSV/JSON export | `title`, `stream`, `columns[]` (`field`, `label`, `format`, `unit`, `labels`) |

## Watch Integration Example (`una-app-kit`)

```cpp
#include "BlazeManifestEmbed.hpp"
#include "una_kit/BlazeBridge.hpp"

// On Service startup (writes only if missing or changed):
UnaKit::BlazeBridge::ensureManifest(
    mKernel.fs,
    UnaKit::BlazeManifest::kManifestJson,
    UnaKit::BlazeManifest::kManifestJsonLen);

// Whenever a new record commits (zero heap, bounded 32 KB + .prev.jsonl):
char line[256]{};
std::snprintf(line, sizeof(line), "{\"day\":\"%s\",\"score\":%u}", dayStr, score);
UnaKit::BlazeBridge::appendJsonLine(mKernel.fs, "blaze_daily.jsonl", line);
```

## Schema v2: `routine_builder` Extension

Apps with `schema_version: 2` may include an optional `routine_builder` object to expose a declarative routine/workout builder in Blaze (**Plan → `<App>`**). Blaze persists user-created routines locally in SQLite (`app_routines` and per-app `app_learned_exercises`) so edits survive watch resets and firmware updates, and syncs active routines back to the watch at `output_path`.

### Manifest Fields

| Field | Type | Description |
|---|---|---|
| `output_path` | `string` | Relative path inside `/Apps/<AppDir>/` (or `../SharedData/<single_name>.json`), strictly validated against path traversal |
| `output_format` | `string` | `"routines_v1"` (default, structured routines with optional supersets/circuits) or `"flat_items_id_sec"` (compact `{ "items": [{ "id", "sec" }] }` for timed mobility apps) |
| `max_routines` | `int` | Maximum active routines synced to the watch simultaneously |
| `max_items_per_routine` | `int` | Maximum steps per routine (`flat_items_id_sec` counts expanded repeat-block steps) |
| `max_bytes` | `int` | Hard serialized JSON size cap enforced before saving/syncing |
| `min_duration_s` / `max_duration_s` | `int?` | Optional bounds used to clamp hold durations |
| `allow_custom_items` | `bool` | Allow adding freeform exercises beyond `catalog` (per-app learned exercises are only merged into apps where this is `true`) |
| `allow_repeat_blocks` | `bool` | Allow supersets/circuits (`repeat_block` nodes with `rounds` and `rest_between_rounds_s`) |
| `step_fields` | `string[]` | Editable per-step fields (any subset of `"duration_s"`, `"sets"`, `"reps"`, `"rest_s"`). Apps declaring both `"reps"` and `"duration_s"` show a per-exercise **Reps / Hold** toggle (`Reps` mode includes optional `weight` and `weight_unit`) |
| `catalog` | `object[]` | Built-in items: `{ id, name, category?, default_duration_s?, default_sets?, default_reps?, default_rest_s?, bilateral? }` |

### Output Formats

**`flat_items_id_sec`** (e.g., Stretching):

```json
{ "items": [{ "id": 0, "sec": 30 }, { "id": 3, "sec": 45 }] }
```

**`routines_v1`** (e.g., Blaze Workout):

```json
{
  "version": 1,
  "routines": [
    {
      "name": "Upper Strength",
      "nodes": [
        {
          "kind": "repeat_block",
          "label": "SUPERSET",
          "rounds": 3,
          "rest_between_rounds_s": 60,
          "steps": [
            {
              "id": "dumbbell_seated_military_press",
              "name": "Dumbbell Seated Military Press",
              "sets": 1,
              "reps": 12,
              "weight": 12,
              "weight_unit": "lb",
              "rest_s": 30,
              "bilateral": false
            }
          ]
        },
        {
          "kind": "step",
          "step": {
            "id": "plank",
            "name": "Plank",
            "duration_s": 45,
            "sets": 2,
            "rest_s": 30,
            "bilateral": false
          }
        }
      ]
    }
  ]
}
```

### Validation & Security

- `output_path` uses the same path-traversal rules as v1 streams (rejects leading `/`, `\`, NUL bytes, `.`, and `..` outside exact `../SharedData/<single_name>.json`).
- Serialization fails cleanly if `active.len() > max_routines`, `step_count > max_items_per_routine`, or serialized byte length `> max_bytes`.
- Hold durations are clamped to `[min_duration_s, max_duration_s]`.
- Optional `weight` and `weight_unit` (`"lb"` or `"kg"`) are omitted from JSON when unset to stay compact.
- Catalog edits and removals are stored per app in `app_learned_exercises` (`hidden = 1` tombstone for hidden built-in items).
