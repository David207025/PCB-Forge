/**
 * generate-docs.js
 *
 * Scans the Rust backend sources (pcbfapi/src/*.rs), workspace JS/Python
 * automation scripts (scripts/, extension/build-webview.js), and root shell
 * scripts (*.sh) to generate up-to-date Markdown documentation in docs/.
 *
 * Usage:
 *   pnpm docs
 *   node scripts/generate-docs.js
 */

const fs = require('fs');
const path = require('path');

const rootDir = path.resolve(__dirname, '..');
const docsDir = path.join(rootDir, 'docs');

if (!fs.existsSync(docsDir)) {
  fs.mkdirSync(docsDir, { recursive: true });
}

/**
 * Extracts Axum HTTP routes registered via `.route("/path", method(handler))`.
 */
function parseRustRoutes(filePath) {
  const content = fs.readFileSync(filePath, 'utf8');
  const routeRegex = /\.route\(\s*"([^"]+)"\s*,\s*(get|post|put|delete|patch)\(\s*([a-zA-Z0-9_:]+)\s*\)\s*\)/g;
  const routes = [];
  let match;
  while ((match = routeRegex.exec(content)) !== null) {
    routes.push({
      path: match[1],
      method: match[2].toUpperCase(),
      handler: match[3],
    });
  }
  return routes;
}

/**
 * Extracts Rust module doc comments (//!), item doc comments (///), and signatures.
 */
function parseRustFile(filePath) {
  const content = fs.readFileSync(filePath, 'utf8');
  const lines = content.split('\n');
  const fileName = path.basename(filePath);

  const moduleDocs = [];
  const items = [];
  let currentDoc = [];
  let inModuleDocs = true;

  const itemStartRegex =
    /^(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?(?:fn|struct|enum|type|trait|const)\s+/;

  for (let i = 0; i < lines.length; i++) {
    const trimmed = lines[i].trim();

    if (trimmed.startsWith('//!')) {
      if (inModuleDocs) {
        moduleDocs.push(trimmed.replace(/^\/\/!\s?/, ''));
      }
      continue;
    }

    if (trimmed.length > 0 && !trimmed.startsWith('//')) {
      inModuleDocs = false;
    }

    if (trimmed.startsWith('///')) {
      currentDoc.push(trimmed.replace(/^\/\/\/\s?/, ''));
      continue;
    }

    if (currentDoc.length > 0) {
      if (trimmed.startsWith('#[')) {
        continue;
      }

      if (itemStartRegex.test(trimmed)) {
        let sig = trimmed;
        let j = i;
        while (!sig.includes('{') && !sig.endsWith(';') && j + 1 < lines.length) {
          j++;
          const next = lines[j].trim();
          if (next.length === 0) break;
          sig += ' ' + next;
        }
        sig = sig.replace(/\{.*$/, '').replace(/;$/, '').replace(/\s+/g, ' ').trim();

        items.push({
          signature: sig,
          doc: currentDoc.join('\n'),
          line: i + 1,
        });
        currentDoc = [];
      } else if (trimmed.length > 0 && !trimmed.startsWith('//')) {
        currentDoc = [];
      }
    }
  }

  return {
    fileName,
    moduleDoc: moduleDocs.join('\n'),
    items,
  };
}

/**
 * Cleans raw JSDoc block text into readable Markdown lines.
 */
function cleanJsDoc(rawDoc) {
  return rawDoc
    .split('\n')
    .map((l) => l.replace(/^\s*\*\s?/, '').trimEnd())
    .join('\n')
    .trim();
}

/**
 * Extracts a file-level header JSDoc block (if at top of file) and any
 * function/class JSDoc blocks from a JS/TS file.
 */
function parseJsTsFile(filePath) {
  const content = fs.readFileSync(filePath, 'utf8');
  const relPath = path.relative(rootDir, filePath);

  let headerDoc = '';
  let searchStart = 0;

  // Check for leading JSDoc block at the top of the file
  const headerMatch = content.match(/^\s*\/\*\*([\s\S]*?)\*\//);
  if (headerMatch) {
    headerDoc = cleanJsDoc(headerMatch[1]);
    searchStart = headerMatch[0].length;
  }

  const rest = content.slice(searchStart);
  const items = [];
  const blockRegex = /\/\*\*([\s\S]*?)\*\/\s*\n\s*([^\n]+)/g;
  let match;

  while ((match = blockRegex.exec(rest)) !== null) {
    const rawDoc = match[1];
    const nextLine = match[2].trim();

    // Only keep real declarations (avoid capturing `const fs = require(...)`, etc.)
    if (
      !/^(?:export\s+)?(?:async\s+)?function\s+/.test(nextLine) &&
      !/^(?:export\s+)?class\s+/.test(nextLine)
    ) {
      continue;
    }

    const signature = nextLine.replace(/\{.*$/, '').trim();
    const doc = cleanJsDoc(rawDoc);

    items.push({ signature, doc });
  }

  return {
    relPath,
    headerDoc,
    items,
  };
}

/**
 * Extracts the leading comment header from a shell script (.sh).
 */
function parseShellScript(filePath) {
  const content = fs.readFileSync(filePath, 'utf8');
  const relPath = path.relative(rootDir, filePath);
  const lines = content.split('\n');
  const comments = [];

  for (const line of lines) {
    const trimmed = line.trim();
    if (trimmed.startsWith('#!')) continue;
    if (trimmed.startsWith('#')) {
      const text = trimmed.replace(/^#\s?/, '');
      // Skip decorative divider lines like "# ====="
      if (/^[=\-]{5,}$/.test(text.trim())) continue;
      comments.push(text);
    } else if (trimmed.length > 0) {
      break;
    }
  }

  return {
    relPath,
    headerDoc: comments.join('\n').trim(),
  };
}

/**
 * Extracts a short summary from a Python script's docstrings or top comments.
 */
function parsePythonScript(filePath) {
  const content = fs.readFileSync(filePath, 'utf8');
  const relPath = path.relative(rootDir, filePath);
  const lines = content.split('\n');
  const funcs = [];

  const fnRegex = /^def\s+([a-zA-Z0-9_]+\([^)]*\))\s*:(?:\s*\n\s*"""([\s\S]*?)""")?/gm;
  let match;
  while ((match = fnRegex.exec(content)) !== null) {
    funcs.push({
      signature: `def ${match[1]}`,
      doc: match[2] ? match[2].trim() : '',
    });
  }

  const headerComments = [];
  for (const line of lines) {
    const trimmed = line.trim();
    if (trimmed.startsWith('#')) {
      headerComments.push(trimmed.replace(/^#\s?/, ''));
    } else if (trimmed.length > 0) {
      break;
    }
  }

  return {
    relPath,
    headerDoc: headerComments.join('\n').trim(),
    funcs,
  };
}

console.log('📚 Generating documentation...');

// ── 1. Rust pcbfapi documentation ────────────────────────────────────────────
const srcDir = path.join(rootDir, 'pcbfapi', 'src');
const preferredOrder = ['main.rs', 'access.rs', 'service.rs', 'forge.rs', 'definitions.rs', 'tray.rs'];
const discoveredRs = fs
  .readdirSync(srcDir)
  .filter((f) => f.endsWith('.rs'));

discoveredRs.sort((a, b) => {
  const ia = preferredOrder.indexOf(a);
  const ib = preferredOrder.indexOf(b);
  if (ia !== -1 && ib !== -1) return ia - ib;
  if (ia !== -1) return -1;
  if (ib !== -1) return 1;
  return a.localeCompare(b);
});

let rustMd = '# PCB-Forge API (`pcbfapi`) Documentation\n\n';
rustMd += '> Auto-generated by `node scripts/generate-docs.js` from Rust source files in `pcbfapi/src/`.\n\n';

const mainRsPath = path.join(srcDir, 'main.rs');
if (fs.existsSync(mainRsPath)) {
  const routes = parseRustRoutes(mainRsPath);
  if (routes.length > 0) {
    rustMd += '## HTTP Endpoints (`127.0.0.1:47210`)\n\n';
    rustMd += '| Method | Path | Handler |\n';
    rustMd += '| --- | --- | --- |\n';
    for (const r of routes) {
      rustMd += `| \`${r.method}\` | \`${r.path}\` | \`${r.handler}\` |\n`;
    }
    rustMd += '\n---\n\n';
  }
}

for (const file of discoveredRs) {
  const fullPath = path.join(srcDir, file);
  const parsed = parseRustFile(fullPath);
  rustMd += `## Module: \`pcbfapi/src/${parsed.fileName}\`\n\n`;
  if (parsed.moduleDoc) {
    rustMd += `${parsed.moduleDoc}\n\n`;
  }

  if (parsed.items.length > 0) {
    rustMd += '### Declarations & Functions\n\n';
    for (const item of parsed.items) {
      rustMd += `#### \`${item.signature}\`\n\n`;
      rustMd += `${item.doc}\n\n`;
      rustMd += '---\n\n';
    }
  } else if (!parsed.moduleDoc) {
    rustMd += '*(No doc comments found in this module.)*\n\n---\n\n';
  }
}

fs.writeFileSync(path.join(docsDir, 'pcbfapi.md'), rustMd, 'utf8');
console.log('✅ Generated docs/pcbfapi.md');

// ── 2. Scripts documentation ─────────────────────────────────────────────────
const jsScripts = [
  'scripts/package-extension.js',
  'scripts/deploy-extension.js',
  'scripts/update-version.js',
  'scripts/version-ui.js',
  'scripts/generate-docs.js',
  'extension/build-webview.js',
];

const pyScripts = [
  'scripts/generate_icons.py',
  'scripts/patch_formula.py',
];

const shScripts = [
  'build-vsix.sh',
  'install-api.sh',
  'release.sh',
  'retag.sh',
  'wipe-tag.sh',
];

let scriptsMd = '# PCB-Forge Scripts Documentation\n\n';
scriptsMd += '> Auto-generated by `node scripts/generate-docs.js` for workspace build, versioning, and release scripts.\n\n';

scriptsMd += '## JavaScript Scripts\n\n';
for (const s of jsScripts) {
  const fullPath = path.join(rootDir, s);
  if (!fs.existsSync(fullPath)) continue;
  const parsed = parseJsTsFile(fullPath);
  scriptsMd += `### \`${parsed.relPath}\`\n\n`;
  if (parsed.headerDoc) {
    scriptsMd += '```text\n' + parsed.headerDoc + '\n```\n\n';
  }
  if (parsed.items.length > 0) {
    for (const item of parsed.items) {
      scriptsMd += `#### \`${item.signature}\`\n\n`;
      scriptsMd += `${item.doc}\n\n`;
    }
  } else if (!parsed.headerDoc) {
    scriptsMd += '*(No JSDoc blocks found.)*\n\n';
  }
  scriptsMd += '---\n\n';
}

scriptsMd += '## Python Scripts\n\n';
for (const s of pyScripts) {
  const fullPath = path.join(rootDir, s);
  if (!fs.existsSync(fullPath)) continue;
  const parsed = parsePythonScript(fullPath);
  scriptsMd += `### \`${parsed.relPath}\`\n\n`;
  if (parsed.headerDoc) {
    scriptsMd += `${parsed.headerDoc}\n\n`;
  }
  if (parsed.funcs.length > 0) {
    for (const fn of parsed.funcs) {
      scriptsMd += `#### \`${fn.signature}\`\n\n`;
      if (fn.doc) scriptsMd += `${fn.doc}\n\n`;
    }
  } else if (!parsed.headerDoc) {
    scriptsMd += '*(No top-level functions or header comments found.)*\n\n';
  }
  scriptsMd += '---\n\n';
}

scriptsMd += '## Shell Scripts\n\n';
for (const s of shScripts) {
  const fullPath = path.join(rootDir, s);
  if (!fs.existsSync(fullPath)) continue;
  const parsed = parseShellScript(fullPath);
  scriptsMd += `### \`${parsed.relPath}\`\n\n`;
  if (parsed.headerDoc) {
    scriptsMd += '```text\n' + parsed.headerDoc + '\n```\n\n';
  } else {
    scriptsMd += '*(No header comments found.)*\n\n';
  }
  scriptsMd += '---\n\n';
}

fs.writeFileSync(path.join(docsDir, 'scripts.md'), scriptsMd, 'utf8');
console.log('✅ Generated docs/scripts.md');

// ── 3. Documentation Index ───────────────────────────────────────────────────
let indexMd = '# PCB-Forge Technical Documentation\n\n';
indexMd += '> Auto-generated by `node scripts/generate-docs.js`.\n\n';
indexMd += 'Welcome to the PCB-Forge internal documentation.\n\n';
indexMd += '- [Rust API Backend (`pcbfapi`)](./pcbfapi.md) — HTTP endpoints, KiCad access checks, daemon service manager, Typst compiler world, asset exporter, and system tray.\n';
indexMd += '- [Scripts & Automation](./scripts.md) — JavaScript, Python, and shell scripts for packaging, deployment, versioning, doc generation, and releases.\n';
indexMd += '- [Project README](../README.md) — Architecture overview, setup instructions, and VS Code extension command reference.\n';

fs.writeFileSync(path.join(docsDir, 'README.md'), indexMd, 'utf8');
console.log('✅ Generated docs/README.md');

console.log('🎉 Documentation generation completed in docs/ folder.');
