#!/bin/bash
# ==============================================================================
# run-test.sh — Reproducible end-to-end test runner for PCB Forge
# ==============================================================================
#
# Runs the local verification pipeline against pcbfapi:
#   1. Ensures pcbfapi is reachable on 127.0.0.1:47210 (auto-starts it if found)
#   2. Copies template definitions from test/templates/ into ~/.pcb-forge/templates/src/
#   3. Triggers schema generation via POST /gen-templates
#   4. Points $schema in the .pcbf file to the local generated schema URI
#   5. Compiles test.pcbf (or a supplied project file) via POST /gen-project
#   6. Verifies the compiled PDF and per-page output folders
#
# Usage:
#   ./run-test.sh                  # Runs against test/test.pcbf
#   ./run-test.sh path/to/p.pcbf   # Runs against a custom .pcbf project file
#
# Optional env vars:
#   PCBF_API_URL  (default: http://127.0.0.1:47210)
# ==============================================================================

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$SCRIPT_DIR"

API_BASE="${PCBF_API_URL:-http://127.0.0.1:47210}"
PCBF_HOME="${HOME}/.pcb-forge"
TEMPLATES_SRC="${PCBF_HOME}/templates/src"
TEMPLATES_GENERATED="${PCBF_HOME}/templates/generated"
LOCAL_TEMPLATES_DIR="${SCRIPT_DIR}/templates"
PROJECT_FILE="${1:-${SCRIPT_DIR}/test.pcbf}"

STARTED_API=false
API_PID=""

cleanup() {
  if [[ "$STARTED_API" == true && -n "$API_PID" ]]; then
    echo "Stopping temporary pcbfapi process (PID ${API_PID})..."
    kill "$API_PID" 2>/dev/null || true
    wait "$API_PID" 2>/dev/null || true
  fi
}
trap cleanup EXIT

is_api_running() {
  local code
  code="$(curl -s -o /dev/null -w '%{http_code}' --connect-timeout 1 "${API_BASE}/" || true)"
  [[ -n "$code" && "$code" != "000" ]]
}

check_api_response() {
  local label="$1"
  local response="$2"
  local http_code body

  http_code="$(tail -n1 <<< "$response")"
  body="$(sed '$d' <<< "$response")"

  if command -v python3 >/dev/null 2>&1; then
    python3 - "$label" "$http_code" "$body" <<'PY'
import json, sys

label, code_str, raw = sys.argv[1], sys.argv[2], sys.argv[3].strip()
code = int(code_str) if code_str.isdigit() else 0

try:
    data = json.loads(raw) if raw else {}
except Exception:
    data = {}

status = data.get("status", "")
message = data.get("message", raw)

if code < 200 or code >= 300:
    print(f"{label} failed (HTTP {code}): {message or '<empty response>'}", file=sys.stderr)
    sys.exit(1)

if status and status != "success":
    print(f"{label} returned status '{status}': {message}", file=sys.stderr)
    sys.exit(1)

print(f"{label}: {message or 'OK'}")
PY
  else
    if [[ ! "$http_code" =~ ^2[0-9]{2}$ ]]; then
      echo "${label} failed (HTTP ${http_code}): ${body:-<empty response>}" >&2
      exit 1
    fi
    if [[ "$body" == *'"status":"error"'* || "$body" == *'"status": "error"'* ]]; then
      echo "${label} failed: ${body}" >&2
      exit 1
    fi
    echo "${label}: ${body:-OK}"
  fi
}

if [[ ! -f "$PROJECT_FILE" ]]; then
  echo "Project file not found: ${PROJECT_FILE}" >&2
  exit 1
fi
PROJECT_FILE="$(cd "$(dirname "$PROJECT_FILE")" && pwd)/$(basename "$PROJECT_FILE")"
PROJECT_DIR="$(dirname "$PROJECT_FILE")"

case "$PROJECT_FILE" in
  *.pcbf) OUTPUT_PDF="${PROJECT_FILE%.pcbf}.pdf" ;;
  *.json) OUTPUT_PDF="${PROJECT_FILE%.json}.pdf" ;;
  *)      OUTPUT_PDF="${PROJECT_FILE}.pdf" ;;
esac

if ! command -v curl >/dev/null 2>&1; then
  echo "curl is required but not installed." >&2
  exit 1
fi

if ! command -v kicad-cli >/dev/null 2>&1; then
  echo "kicad-cli not found in PATH — schematic/PCB pages will fail unless KiCad is installed in a standard location discovered by pcbfapi."
fi

# ── Step 1: Ensure pcbfapi is running ─────────────────────────────────────────
if is_api_running; then
  echo "pcbfapi is already running at ${API_BASE}"
elif [[ "$API_BASE" == "http://127.0.0.1:47210" || "$API_BASE" == "http://localhost:47210" ]]; then
  PCBF_BIN=""
  if command -v pcbfapi >/dev/null 2>&1; then
    PCBF_BIN="$(command -v pcbfapi)"
  elif [[ -x "${SCRIPT_DIR}/../target/release/pcbfapi" ]]; then
    PCBF_BIN="${SCRIPT_DIR}/../target/release/pcbfapi"
  elif [[ -x "${SCRIPT_DIR}/../target/debug/pcbfapi" ]]; then
    PCBF_BIN="${SCRIPT_DIR}/../target/debug/pcbfapi"
  fi

  if [[ -z "$PCBF_BIN" ]]; then
    echo "pcbfapi is not running at ${API_BASE} and no pcbfapi binary was found." >&2
    echo "Start it manually or build with: cargo build --release -p pcbfapi" >&2
    exit 1
  fi

  echo "Starting pcbfapi from ${PCBF_BIN}..."
  "$PCBF_BIN" >/tmp/pcbfapi-test.log 2>&1 &
  API_PID=$!
  STARTED_API=true

  for _ in $(seq 1 20); do
    if is_api_running; then
      break
    fi
    sleep 0.5
  done

  if ! is_api_running; then
    echo "pcbfapi failed to start on ${API_BASE}. Check /tmp/pcbfapi-test.log" >&2
    exit 1
  fi
  echo "pcbfapi is ready at ${API_BASE}"
else
  echo "Could not reach pcbfapi at ${API_BASE}" >&2
  exit 1
fi

mkdir -p "$TEMPLATES_SRC"
shopt -s nullglob
tpl_dirs=("${LOCAL_TEMPLATES_DIR}"/*/)
shopt -u nullglob

if [[ ${#tpl_dirs[@]} -gt 0 ]]; then
  echo "Copying templates into ${TEMPLATES_SRC}..."
  for tpl_dir in "${tpl_dirs[@]}"; do
    tpl_name="$(basename "$tpl_dir")"
    mkdir -p "${TEMPLATES_SRC}/${tpl_name}"
    cp -R "${tpl_dir}." "${TEMPLATES_SRC}/${tpl_name}/"
    echo "   • ${tpl_name}"
  done
else
  shopt -s nullglob
  existing_tpls=("${TEMPLATES_SRC}"/*/)
  shopt -u nullglob
  if [[ ${#existing_tpls[@]} -eq 0 ]]; then
    echo "No templates found in ${LOCAL_TEMPLATES_DIR} or ${TEMPLATES_SRC}." >&2
    echo "Place template folders under test/templates/ and re-run." >&2
    exit 1
  fi
  echo "No local test/templates/ directory found — using existing templates in ${TEMPLATES_SRC}."
fi

echo "Generating template schemas via ${API_BASE}/gen-templates..."
gen_tpl_resp="$(curl -sS -w $'\n%{http_code}' -X POST "${API_BASE}/gen-templates")"
check_api_response "Generate templates" "$gen_tpl_resp"

echo "Updating \$schema in $(basename "$PROJECT_FILE")..."
if command -v python3 >/dev/null 2>&1; then
  python3 - "$TEMPLATES_GENERATED" "$PROJECT_FILE" <<'PY'
import json, pathlib, sys, urllib.parse

schema_dir = pathlib.Path(sys.argv[1])
project_path = pathlib.Path(sys.argv[2])

data = json.loads(project_path.read_text(encoding="utf-8"))
current = data.get("$schema", "")

schema_name = "htl.schema.json"
if isinstance(current, str) and current.endswith(".schema.json"):
    parsed_name = urllib.parse.unquote(
        pathlib.PurePosixPath(urllib.parse.urlparse(current).path).name
    )
    if parsed_name:
        schema_name = parsed_name

schema_path = schema_dir / schema_name
if not schema_path.is_file():
    print(f"Schema not found at {schema_path}", file=sys.stderr)
    sys.exit(1)

schema_uri = schema_path.resolve().as_uri()
if data.get("$schema") != schema_uri:
    data["$schema"] = schema_uri
    project_path.write_text(
        json.dumps(data, indent=2, ensure_ascii=False) + "\n",
        encoding="utf-8",
    )
    print(f"Updated $schema to {schema_uri}")
else:
    print(f"$schema already points to {schema_uri}")
PY
else
  echo "python3 not found; skipping \$schema update." >&2
fi

echo "Compiling ${PROJECT_FILE} via ${API_BASE}/gen-project..."
if command -v python3 >/dev/null 2>&1; then
  payload="$(python3 -c 'import json, sys; print(json.dumps({"path": sys.argv[1]}))' "$PROJECT_FILE")"
else
  escaped_path="${PROJECT_FILE//\\/\\\\}"
  escaped_path="${escaped_path//\"/\\\"}"
  payload="{\"path\":\"${escaped_path}\"}"
fi

gen_proj_resp="$(curl -sS -w $'\n%{http_code}' \
  -X POST "${API_BASE}/gen-project" \
  -H "Content-Type: application/json" \
  -d "$payload")"
check_api_response "Generate project PDF" "$gen_proj_resp"

# ── Step 6: Verify generated outputs ──────────────────────────────────────────
echo "Checking generated outputs..."
if [[ -s "$OUTPUT_PDF" ]]; then
  pdf_size="$(du -h "$OUTPUT_PDF" | cut -f1 | xargs)"
  echo "Combined PDF: ${OUTPUT_PDF} (${pdf_size})"
else
  echo "Expected combined PDF not found or empty at ${OUTPUT_PDF}" >&2
  exit 1
fi

shopt -s nullglob
page_dirs=("${PROJECT_DIR}"/page_*)
shopt -u nullglob
if [[ ${#page_dirs[@]} -gt 0 ]]; then
  echo "   Page output directories:"
  for p in "${page_dirs[@]}"; do
    [[ -d "$p" ]] && echo "   • $(basename "$p")/"
  done
fi

echo "Test setup completed."