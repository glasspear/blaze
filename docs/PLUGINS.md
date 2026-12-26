# Blaze Desktop Plugin Architecture (v1 — Design Spec)

A Calibre-style, out-of-process plugin system that lets contributors add importers, data providers, route providers, and custom dashboards to **Blaze** without modifying core Rust/React code.

Plugins reuse the declarative widget schema from [BLAZE_APP_PROTOCOL.md](BLAZE_APP_PROTOCOL.md) so every plugin automatically renders native, light/dark-themed charts, KPIs, heatmaps, and tables with **zero arbitrary HTML/JS execution**.

---

## 1. Directory Layout

Each plugin lives in its own folder under Blaze's local app-data directory:

```text
<blaze_data_dir>/plugins/<plugin-id>/
├── plugin.json        # Required manifest (<= 32 KB, pure ASCII)
└── <entrypoint>       # Executable binary or script (e.g. run.py, plugin)
```

---

## 2. Manifest Schema (`plugin.json`, `schema_version: 1`)

```json
{
  "schema_version": 1,
  "id": "health-connect-export",
  "name": "Android Health Connect",
  "version": "0.1.0",
  "description": "Import Android Health Connect backup ZIP exports (nutrition, weight, sleep, HRV).",
  "runtime": "stdio",
  "entrypoint": ["python3", "run.py"],
  "capabilities": ["importer", "dashboard"],
  "file_extensions": ["zip"],
  "settings": [
    {
      "id": "import_nutrition",
      "label": "Import nutrition records",
      "type": "bool",
      "default": true
    },
    {
      "id": "api_token",
      "label": "Optional API Token",
      "type": "string",
      "secret": true
    }
  ],
  "streams": [
    { "id": "daily", "key_field": "day" }
  ],
  "widgets": [
    {
      "type": "kpi_row",
      "items": [
        { "label": "Weight", "stream": "daily", "field": "weight_kg", "format": "number", "unit": "kg" },
        { "label": "Calories", "stream": "daily", "field": "calories_kcal", "format": "int", "unit": "kcal" }
      ]
    }
  ]
}
```

### Fields

| Field | Required | Description |
|---|---|---|
| `schema_version` | Yes | Always `1` |
| `id` | Yes | Stable slug (`[a-z0-9-]+`, <= 48 chars), matches folder name |
| `name` | Yes | Display name in Settings and sidebar |
| `version` | Yes | Semantic version string |
| `description` | No | Short plain-text summary |
| `runtime` | Yes | `"stdio"` (v1). Reserved: `"wasm"` (future zero-dependency sandbox) |
| `entrypoint` | Yes | Command array executed inside the plugin directory (no shell interpolation) |
| `capabilities` | Yes | Subset of `"importer"`, `"provider"`, `"route_provider"`, `"dashboard"` |
| `file_extensions` | No | Allowed extensions for `"importer"` plugins (e.g. `["zip", "csv"]`) |
| `settings` | No | Declarative settings rendered in Blaze Settings (`bool`, `int`, `float`, `string`; `secret: true` stored in Blaze's `SecretStore`) |
| `streams` / `widgets` | No | Reuses [BLAZE_APP_PROTOCOL.md](BLAZE_APP_PROTOCOL.md) stream & widget schemas |

---

## 3. Runtime Contract (JSON over `stdin` / `stdout`)

Blaze spawns `entrypoint` directly (no shell), writes one JSON request to `stdin`, closes `stdin`, and reads one JSON response from `stdout`. Logs go to `stderr`.

### Request Envelope

```json
{
  "protocol_version": 1,
  "action": "import_file",
  "config": { "import_nutrition": true },
  "file_path": "/path/to/HealthConnect.zip",
  "date_range": { "from": "2026-12-01", "to": "2026-12-26" },
  "context": { "units": "metric" }
}
```

Supported `action` values by capability:
- `importer`: `"import_file"` (with `file_path`)
- `provider`: `"sync"` (with `date_range`), `"test_connection"`
- `route_provider`: `"list_routes"`, `"fetch_route"`
- `dashboard`: `"refresh"` (optional; returns updated snapshots/streams)

### Response Envelope

```json
{
  "ok": true,
  "streams": {
    "daily": [
      { "day": "2026-12-25", "weight_kg": 71.4, "calories_kcal": 2450 }
    ]
  },
  "snapshots": {},
  "activities": [],
  "planned_workouts": [],
  "routes": [],
  "warnings": [],
  "error": null
}
```

If `ok` is `false` (or the process exits non-zero), Blaze surfaces `error` (or capped `stderr`) in a toast without affecting core state.

---

## 4. Security & Isolation Guardrails

- **Opt-in execution:** Plugins are disabled by default until explicitly enabled by the user.
- **No shell interpolation:** `entrypoint` is invoked directly with argv.
- **Resource bounds:**
  - Execution timeout: `30s` (configurable up to `120s` for bulk imports).
  - `stdout` cap: `16 MB`; `stderr` cap: `64 KB`.
  - Stream/widget limits reuse `BLAZE_APP_PROTOCOL.md` validation rules.
- **Secret isolation:** Fields marked `"secret": true` live in Blaze's `SecretStore` and are passed only to the owning plugin's `stdin` config — never logged or exposed to other plugins.
- **Path validation:** `plugin.json` `entrypoint` paths must resolve inside the plugin directory (no `..` traversal).
- **No UI code injection:** Plugins cannot ship React, HTML, or JS; all UI renders through Blaze's existing themed widget library.

---

## 5. Minimal Python Example (`run.py`)

```python
#!/usr/bin/env python3
import json, sys

req = json.load(sys.stdin)
action = req.get("action")

if action == "import_file":
    path = req["file_path"]
    # Parse file and emit Blaze stream records
    resp = {
        "ok": True,
        "streams": {
            "daily": [{"day": "2026-12-26", "calories_kcal": 2300}]
        },
        "warnings": [],
    }
else:
    resp = {"ok": False, "error": f"Unsupported action: {action}"}

json.dump(resp, sys.stdout)
```

---

## 6. Phased Rollout

1. **Phase 1 — Plugin Host v1 (`stdio` + `importer` + `dashboard`):**
   - Discovery & manifest validation in `crates/blaze-core/src/plugins/`.
   - Safe subprocess runner with timeout & output caps.
   - Store plugin stream records using existing `watch_apps` / `app_records` / `AppDashboard` pipeline.
   - First reference plugin (e.g. Android Health Connect export, Weather enrichment, or Smart Scale CSV).
2. **Phase 2 — `provider` & `route_provider` hooks + Settings UI:**
   - Render `plugin.json` `settings[]` in Blaze Settings with `SecretStore` integration.
   - Hook `provider` and `route_provider` plugins into main Sync and Routes.
3. **Phase 3 — Optional WASM Runtime & Registry:**
   - Add `"runtime": "wasm"` (e.g. `extism` / `wasmtime`) using the exact same JSON envelope for zero-dependency cross-platform single-file plugins.
   - Document a lightweight community plugin index.
