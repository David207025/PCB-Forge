/**
 * version-ui.js
 *
 * Launches a tiny local web UI to view and update the API (pcbfapi) and
 * VS Code extension versions independently, without shipping any dev tooling
 * inside the published extension.
 *
 * Usage:
 *   pnpm version:ui
 *   node scripts/version-ui.js
 *
 * Tip: To open the UI inside a VS Code editor tab, run "Simple Browser: Show"
 * from the Command Palette and paste the printed http://127.0.0.1:<port> URL.
 */

const http = require('http');
const { exec } = require('child_process');
const {
  getVersions,
  updateApiVersion,
  updateExtensionVersion,
  isValidVersion,
} = require('./update-version');

function renderHtml(versions) {
  return `<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="UTF-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1.0" />
  <title>PCB Forge — Version Manager</title>
  <style>
    :root {
      color-scheme: dark;
      --bg: #1e1e1e;
      --card: #252526;
      --border: #3c3c3c;
      --text: #cccccc;
      --text-bright: #ffffff;
      --muted: #8a8a8a;
      --accent: #007acc;
      --accent-hover: #1a8ad4;
      --ok: #4ec9b0;
      --err: #f48771;
      --input-bg: #3c3c3c;
    }
    * { box-sizing: border-box; }
    body {
      margin: 0;
      min-height: 100vh;
      display: flex;
      align-items: center;
      justify-content: center;
      font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
      background: var(--bg);
      color: var(--text);
      padding: 24px;
    }
    .card {
      width: 100%;
      max-width: 440px;
      background: var(--card);
      border: 1px solid var(--border);
      border-radius: 8px;
      padding: 24px;
      box-shadow: 0 8px 24px rgba(0, 0, 0, 0.35);
    }
    h1 {
      margin: 0 0 6px;
      font-size: 18px;
      font-weight: 600;
      color: var(--text-bright);
    }
    .subtitle {
      margin: 0 0 20px;
      font-size: 12px;
      color: var(--muted);
    }
    .field {
      margin-bottom: 18px;
      padding: 12px;
      border: 1px solid var(--border);
      border-radius: 6px;
      background: rgba(255, 255, 255, 0.02);
    }
    .field-header {
      display: flex;
      justify-content: space-between;
      align-items: baseline;
      margin-bottom: 8px;
    }
    label {
      font-size: 13px;
      font-weight: 600;
      color: var(--text-bright);
    }
    .current {
      font-size: 11px;
      color: var(--muted);
      font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    }
    input[type="text"] {
      width: 100%;
      padding: 8px 10px;
      font-size: 14px;
      font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
      color: var(--text-bright);
      background: var(--input-bg);
      border: 1px solid #4d4d4d;
      border-radius: 4px;
      outline: none;
    }
    input[type="text"]:focus {
      border-color: var(--accent);
    }
    .files {
      margin-top: 6px;
      font-size: 11px;
      color: var(--muted);
      line-height: 1.4;
    }
    .bumps {
      display: flex;
      gap: 6px;
      margin-top: 8px;
    }
    .bump {
      flex: 1;
      padding: 4px 6px;
      font-size: 11px;
      color: var(--text);
      background: transparent;
      border: 1px solid var(--border);
      border-radius: 4px;
      cursor: pointer;
    }
    .bump:hover {
      background: #333333;
      border-color: #5a5a5a;
      color: var(--text-bright);
    }
    .actions {
      display: flex;
      gap: 10px;
      margin-top: 20px;
    }
    button.primary {
      flex: 1;
      padding: 9px 14px;
      font-size: 13px;
      font-weight: 600;
      color: #fff;
      background: var(--accent);
      border: none;
      border-radius: 4px;
      cursor: pointer;
    }
    button.primary:hover:not(:disabled) {
      background: var(--accent-hover);
    }
    button.primary:disabled {
      opacity: 0.45;
      cursor: not-allowed;
    }
    button.secondary {
      padding: 9px 14px;
      font-size: 13px;
      color: var(--text);
      background: transparent;
      border: 1px solid var(--border);
      border-radius: 4px;
      cursor: pointer;
    }
    button.secondary:hover {
      background: #333333;
      color: var(--text-bright);
    }
    .status {
      margin-top: 14px;
      font-size: 12px;
      line-height: 1.5;
      white-space: pre-wrap;
      display: none;
    }
    .status.ok { display: block; color: var(--ok); }
    .status.err { display: block; color: var(--err); }
  </style>
</head>
<body>
  <div class="card">
    <h1>PCB Forge — Version Manager</h1>
    <p class="subtitle">Update the API and/or VS Code extension versions independently.</p>

    <form id="versionForm">
      <div class="field">
        <div class="field-header">
          <label for="apiVersion">API Version</label>
          <span class="current" id="apiCurrent">current: ${versions.api}</span>
        </div>
        <input id="apiVersion" name="apiVersion" type="text" value="${versions.api}" autocomplete="off" />
        <div class="bumps">
          <button type="button" class="bump" data-target="apiVersion" data-part="patch">+patch</button>
          <button type="button" class="bump" data-target="apiVersion" data-part="minor">+minor</button>
          <button type="button" class="bump" data-target="apiVersion" data-part="major">+major</button>
        </div>
        <div class="files">Updates: <code>pcbfapi/Cargo.toml</code></div>
      </div>

      <div class="field">
        <div class="field-header">
          <label for="extVersion">Extension Version</label>
          <span class="current" id="extCurrent">current: ${versions.extension}</span>
        </div>
        <input id="extVersion" name="extVersion" type="text" value="${versions.extension}" autocomplete="off" />
        <div class="bumps">
          <button type="button" class="bump" data-target="extVersion" data-part="patch">+patch</button>
          <button type="button" class="bump" data-target="extVersion" data-part="minor">+minor</button>
          <button type="button" class="bump" data-target="extVersion" data-part="major">+major</button>
        </div>
        <div class="files">Updates: <code>package.json</code>, <code>extension/package.json</code>, <code>extension/web-ui/package.json</code></div>
      </div>

      <div class="actions">
        <button type="submit" class="primary" id="submitBtn" disabled>Submit</button>
        <button type="button" class="secondary" id="closeBtn">Close Server</button>
      </div>
    </form>

    <div class="status" id="status"></div>
  </div>

  <script>
    let current = ${JSON.stringify(versions)};
    const apiInput = document.getElementById('apiVersion');
    const extInput = document.getElementById('extVersion');
    const apiCurrent = document.getElementById('apiCurrent');
    const extCurrent = document.getElementById('extCurrent');
    const submitBtn = document.getElementById('submitBtn');
    const statusEl = document.getElementById('status');

    function syncSubmitState() {
      const changed = apiInput.value.trim() !== current.api || extInput.value.trim() !== current.extension;
      submitBtn.disabled = !changed;
    }

    apiInput.addEventListener('input', syncSubmitState);
    extInput.addEventListener('input', syncSubmitState);

    function bumpVersion(value, part) {
      const match = value.trim().match(/^(\\d+)\\.(\\d+)\\.(\\d+)/);
      if (!match) return value;
      let major = Number(match[1]);
      let minor = Number(match[2]);
      let patch = Number(match[3]);
      if (part === 'major') { major++; minor = 0; patch = 0; }
      else if (part === 'minor') { minor++; patch = 0; }
      else { patch++; }
      return major + '.' + minor + '.' + patch;
    }

    document.querySelectorAll('.bump').forEach((btn) => {
      btn.addEventListener('click', () => {
        const input = document.getElementById(btn.dataset.target);
        input.value = bumpVersion(input.value, btn.dataset.part);
        syncSubmitState();
      });
    });

    document.getElementById('versionForm').addEventListener('submit', async (e) => {
      e.preventDefault();
      submitBtn.disabled = true;
      statusEl.className = 'status';
      statusEl.textContent = '';

      try {
        const res = await fetch('/update', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({
            api: apiInput.value.trim(),
            extension: extInput.value.trim(),
          }),
        });
        const data = await res.json();
        if (!res.ok) {
          statusEl.className = 'status err';
          statusEl.textContent = '❌ ' + (data.error || 'Update failed.');
          syncSubmitState();
          return;
        }
        current = data.versions;
        apiCurrent.textContent = 'current: ' + current.api;
        extCurrent.textContent = 'current: ' + current.extension;
        apiInput.value = current.api;
        extInput.value = current.extension;
        statusEl.className = 'status ok';
        statusEl.textContent = data.updated.length
          ? '✅ Updated:\\n' + data.updated.map((f) => '  • ' + f).join('\\n')
          : 'No files changed.';
      } catch (err) {
        statusEl.className = 'status err';
        statusEl.textContent = '❌ Request failed: ' + err.message;
      } finally {
        syncSubmitState();
      }
    });

    document.getElementById('closeBtn').addEventListener('click', async () => {
      try { await fetch('/shutdown', { method: 'POST' }); } catch {}
      document.querySelector('.card').innerHTML =
        '<h1>Server Closed</h1><p class="subtitle" style="margin:0;">You can close this tab now.</p>';
    });
  </script>
</body>
</html>`;
}

function openBrowser(url) {
  const cmd =
    process.platform === 'darwin'
      ? `open "${url}"`
      : process.platform === 'win32'
        ? `start "" "${url}"`
        : `xdg-open "${url}"`;
  exec(cmd, () => {});
}

const server = http.createServer((req, res) => {
  if (req.method === 'GET' && req.url === '/') {
    res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
    res.end(renderHtml(getVersions()));
    return;
  }

  if (req.method === 'POST' && req.url === '/update') {
    let body = '';
    req.on('data', (chunk) => { body += chunk; });
    req.on('end', () => {
      try {
        const payload = JSON.parse(body || '{}');
        const nextApi = typeof payload.api === 'string' ? payload.api.trim() : '';
        const nextExt = typeof payload.extension === 'string' ? payload.extension.trim() : '';

        if (!isValidVersion(nextApi)) {
          res.writeHead(400, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ error: `Invalid API version "${nextApi}". Expected semver like 0.4.1.` }));
          return;
        }
        if (!isValidVersion(nextExt)) {
          res.writeHead(400, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ error: `Invalid Extension version "${nextExt}". Expected semver like 0.4.1.` }));
          return;
        }

        const before = getVersions();
        const updated = [];

        if (nextApi !== before.api) {
          updated.push(...updateApiVersion(nextApi));
        }
        if (nextExt !== before.extension) {
          updated.push(...updateExtensionVersion(nextExt));
        }

        res.writeHead(200, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ updated, versions: getVersions() }));
      } catch (err) {
        res.writeHead(500, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ error: err.message }));
      }
    });
    return;
  }

  if (req.method === 'POST' && req.url === '/shutdown') {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ ok: true }));
    setTimeout(() => {
      server.close(() => process.exit(0));
    }, 100);
    return;
  }

  res.writeHead(404);
  res.end('Not found');
});

server.listen(0, '127.0.0.1', () => {
  const { port } = server.address();
  const url = `http://127.0.0.1:${port}`;
  console.log(`\n🚀 PCB Forge Version Manager running at: ${url}`);
  console.log('   (In VS Code, you can also open this URL via "Simple Browser: Show".)');
  console.log('   Click "Close Server" in the UI or press Ctrl+C to exit.\n');
  openBrowser(url);
});
