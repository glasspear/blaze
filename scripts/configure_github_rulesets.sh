#!/usr/bin/env bash
# Idempotently configures GitHub Repository Rulesets and PR merge defaults so
# repository admins can push directly while all other contributors must pass
# CI and Code Owner review before merging.
#
# Usage: ./scripts/configure_github_rulesets.sh [owner/repo]
set -euo pipefail

REPO="${1:-glasspear/blaze}"

if ! command -v gh >/dev/null 2>&1; then
  echo "ERROR: GitHub CLI (gh) is required." >&2
  exit 1
fi

echo "Configuring PR merge defaults on ${REPO}..."
gh api -X PATCH "repos/${REPO}" \
  -F allow_squash_merge=true \
  -F allow_merge_commit=false \
  -F allow_rebase_merge=true \
  -F delete_branch_on_merge=true \
  --silent

EXISTING_JSON="$(gh api "repos/${REPO}/rulesets" 2>&1)" || {
  if echo "${EXISTING_JSON}" | grep -qi "403\|Upgrade to GitHub Pro\|make this repository public"; then
    echo "ERROR: GitHub Rulesets require a public repository (or GitHub Pro)." >&2
    echo "Make ${REPO} public, then re-run: ./scripts/configure_github_rulesets.sh ${REPO}" >&2
    exit 1
  fi
  echo "${EXISTING_JSON}" >&2
  exit 1
}

upsert_ruleset() {
  local name="$1"
  local payload="$2"
  local existing_id
  existing_id="$(printf '%s' "${EXISTING_JSON}" | python3 -c '
import json, sys
target = sys.argv[1]
data = json.load(sys.stdin)
for item in data:
    if item.get("name") == target:
        print(item["id"])
        break
' "${name}")"

  if [[ -n "${existing_id}" ]]; then
    echo "Updating existing ruleset '${name}' (id=${existing_id})..."
    printf '%s' "${payload}" | gh api -X PUT "repos/${REPO}/rulesets/${existing_id}" --input - --jq '{id, name, target, enforcement}'
  else
    echo "Creating ruleset '${name}'..."
    printf '%s' "${payload}" | gh api -X POST "repos/${REPO}/rulesets" --input - --jq '{id, name, target, enforcement}'
  fi
}

MAIN_RULESET="$(cat <<'EOF'
{
  "name": "Protect main (admin bypass)",
  "target": "branch",
  "enforcement": "active",
  "conditions": {
    "ref_name": {
      "include": ["~DEFAULT_BRANCH"],
      "exclude": []
    }
  },
  "bypass_actors": [
    {
      "actor_id": 5,
      "actor_type": "RepositoryRole",
      "bypass_mode": "always"
    }
  ],
  "rules": [
    { "type": "deletion" },
    { "type": "non_fast_forward" },
    {
      "type": "pull_request",
      "parameters": {
        "required_approving_review_count": 1,
        "dismiss_stale_reviews_on_push": true,
        "require_code_owner_review": true,
        "require_last_push_approval": false,
        "required_review_thread_resolution": true
      }
    },
    {
      "type": "required_status_checks",
      "parameters": {
        "strict_required_status_checks_policy": false,
        "required_status_checks": [
          { "context": "Build & Test (macos-latest)" },
          { "context": "Build & Test (ubuntu-22.04)" },
          { "context": "Build & Test (windows-latest)" }
        ]
      }
    }
  ]
}
EOF
)"

TAG_RULESET="$(cat <<'EOF'
{
  "name": "Protect release tags (v*)",
  "target": "tag",
  "enforcement": "active",
  "conditions": {
    "ref_name": {
      "include": ["refs/tags/v*"],
      "exclude": []
    }
  },
  "bypass_actors": [
    {
      "actor_id": 5,
      "actor_type": "RepositoryRole",
      "bypass_mode": "always"
    }
  ],
  "rules": [
    { "type": "deletion" },
    { "type": "non_fast_forward" }
  ]
}
EOF
)"

upsert_ruleset "Protect main (admin bypass)" "${MAIN_RULESET}"
upsert_ruleset "Protect release tags (v*)" "${TAG_RULESET}"

echo "Done. Active rulesets on ${REPO}:"
gh api "repos/${REPO}/rulesets" --jq '.[] | {id, name, target, enforcement}'
