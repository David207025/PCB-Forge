/**
 * deploy-extension.js
 *
 * Packages the PCB Forge extension (via scripts/package-extension.js) and immediately
 * installs it into a local VS Code-compatible editor for quick testing.
 *
 * Usage:
 *   node scripts/deploy-extension.js [cliTool]
 *
 * Arguments:
 *   cliTool  (optional) — the VS Code CLI binary to use for install/uninstall.
 *            Defaults to 'code'. Pass 'cursor' or 'code-insiders' as needed.
 *            Example: node scripts/deploy-extension.js cursor
 */

const { execSync } = require('child_process');
const path = require('path');
const { packageExtension, run } = require('./package-extension');

const rootDir = path.resolve(__dirname, '..');
const cliTool = process.argv[2] || 'code';

try {
  console.log(`🚀 Packaging and Deploying via [ ${cliTool} ]...`);

  // ── Step 1: Build & package using the shared pipeline ──────────────────────
  const { outputPath, extensionId, version } = packageExtension();

  // ── Step 2: Uninstall the old version ──────────────────────────────────────
  console.log(`\n🗑️ Uninstalling previous version of ${extensionId}...`);
  try {
    execSync(`${cliTool} --uninstall-extension ${extensionId}`, { stdio: 'inherit', shell: true });
  } catch {
    console.log('⚠️ Note: Extension not previously installed or removal skipped.');
  }

  // ── Step 3: Install the fresh VSIX ─────────────────────────────────────────
  console.log('\n📥 Installing new VSIX...');
  run(`${cliTool} --install-extension "${outputPath}" --force`, rootDir);

  console.log(`\n✅ SUCCESS: PCB Forge v${version} deployed successfully via ${cliTool}!`);
} catch (err) {
  console.error('\n❌ Deployment failed:', err.message);
  process.exit(1);
}