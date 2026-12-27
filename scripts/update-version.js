/**
 * update-version.js
 *
 * Reads and updates versions for the API (pcbfapi) and/or the VS Code extension
 * independently or together.
 *
 * Targets:
 *   - API:       pcbfapi/Cargo.toml ([package] section)
 *   - Extension: package.json, extension/package.json, extension/web-ui/package.json
 *
 * Usage:
 *   node scripts/update-version.js <new-version>                  # updates both
 *   node scripts/update-version.js --api <new-version>            # API only
 *   node scripts/update-version.js --extension <new-version>      # Extension only
 *   node scripts/update-version.js --api 0.4.1 --extension 0.4.2  # independent
 *
 * This script is also invoked automatically by release.sh before tagging
 * and imported by scripts/version-ui.js.
 */

const fs = require('fs');
const path = require('path');

const rootDir = path.resolve(__dirname, '..');

const API_CARGO_TOML = path.join(rootDir, 'pcbfapi', 'Cargo.toml');
const EXTENSION_JSON_FILES = [
  path.join(rootDir, 'package.json'),
  path.join(rootDir, 'extension', 'package.json'),
  path.join(rootDir, 'extension', 'web-ui', 'package.json'),
];

const SEMVER_REGEX = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/;

function isValidVersion(version) {
  return typeof version === 'string' && SEMVER_REGEX.test(version.trim());
}

/**
 * Reads the current API and Extension versions from the workspace manifests.
 * @returns {{ api: string, extension: string }}
 */
function getVersions() {
  let api = '0.0.0';
  if (fs.existsSync(API_CARGO_TOML)) {
    const content = fs.readFileSync(API_CARGO_TOML, 'utf8');
    const match = content.match(/\[package\][\s\S]*?version\s*=\s*"([^"]+)"/);
    if (match) api = match[1];
  }

  let extension = '0.0.0';
  const extPkgPath = path.join(rootDir, 'extension', 'package.json');
  if (fs.existsSync(extPkgPath)) {
    const data = JSON.parse(fs.readFileSync(extPkgPath, 'utf8'));
    if (typeof data.version === 'string') extension = data.version;
  }

  return { api, extension };
}

/**
 * Reads a JSON file, sets `data.version` to `newVersion`, and writes it back.
 * @param {string} filePath - Absolute path to the JSON file
 * @param {string} newVersion
 * @returns {string|null} Relative path if updated, otherwise null
 */
function updateJsonFile(filePath, newVersion) {
  if (!fs.existsSync(filePath)) {
    console.warn(`⚠️ Warning: File not found: ${filePath}`);
    return null;
  }
  const data = JSON.parse(fs.readFileSync(filePath, 'utf8'));
  data.version = newVersion;
  fs.writeFileSync(filePath, JSON.stringify(data, null, 2) + '\n', 'utf8');
  const rel = path.relative(rootDir, filePath);
  console.log(`✅ Updated version in: ${rel} -> ${newVersion}`);
  return rel;
}

/**
 * Updates `version = "x.x.x"` inside the `[package]` section of Cargo.toml.
 * @param {string} filePath - Absolute path to Cargo.toml
 * @param {string} newVersion
 * @returns {string|null} Relative path if updated, otherwise null
 */
function updateCargoToml(filePath, newVersion) {
  if (!fs.existsSync(filePath)) {
    console.warn(`⚠️ Warning: File not found: ${filePath}`);
    return null;
  }
  const content = fs.readFileSync(filePath, 'utf8');
  const updatedContent = content.replace(
    /(\[package\][\s\S]*?version\s*=\s*)"[^"]+"/,
    `$1"${newVersion}"`
  );
  fs.writeFileSync(filePath, updatedContent, 'utf8');
  const rel = path.relative(rootDir, filePath);
  console.log(`✅ Updated version in: ${rel} -> ${newVersion}`);
  return rel;
}

/**
 * Updates the API version (pcbfapi/Cargo.toml).
 * @param {string} newVersion
 * @returns {string[]} Updated relative file paths
 */
function updateApiVersion(newVersion) {
  const rel = updateCargoToml(API_CARGO_TOML, newVersion);
  return rel ? [rel] : [];
}

/**
 * Updates the Extension version (root package.json, extension/package.json, extension/web-ui/package.json).
 * @param {string} newVersion
 * @returns {string[]} Updated relative file paths
 */
function updateExtensionVersion(newVersion) {
  const updated = [];
  for (const filePath of EXTENSION_JSON_FILES) {
    const rel = updateJsonFile(filePath, newVersion);
    if (rel) updated.push(rel);
  }
  return updated;
}

function parseCliArgs(argv) {
  let apiVersion = null;
  let extensionVersion = null;
  let positional = null;

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === '--api') {
      apiVersion = argv[++i];
    } else if (arg === '--extension' || arg === '--ext') {
      extensionVersion = argv[++i];
    } else if (!arg.startsWith('-') && !positional) {
      positional = arg;
    }
  }

  if (positional && !apiVersion && !extensionVersion) {
    apiVersion = positional;
    extensionVersion = positional;
  }

  return { apiVersion, extensionVersion };
}

if (require.main === module) {
  const { apiVersion, extensionVersion } = parseCliArgs(process.argv.slice(2));

  if (!apiVersion && !extensionVersion) {
    console.error('❌ Error: Please provide a version string.');
    console.log('💡 Usage:');
    console.log('   node scripts/update-version.js 0.4.1                  # both API & extension');
    console.log('   node scripts/update-version.js --api 0.4.1            # API only');
    console.log('   node scripts/update-version.js --extension 0.4.1      # extension only');
    console.log('   node scripts/update-version.js --api 0.4.1 --extension 0.4.2');
    process.exit(1);
  }

  if (apiVersion && !isValidVersion(apiVersion)) {
    console.error(`❌ Error: Invalid API semver version: "${apiVersion}"`);
    process.exit(1);
  }
  if (extensionVersion && !isValidVersion(extensionVersion)) {
    console.error(`❌ Error: Invalid Extension semver version: "${extensionVersion}"`);
    process.exit(1);
  }

  console.log('🔄 Updating project versions...\n');
  if (apiVersion) updateApiVersion(apiVersion.trim());
  if (extensionVersion) updateExtensionVersion(extensionVersion.trim());
  console.log('\n🎉 Version update complete!');
}

module.exports = {
  getVersions,
  updateApiVersion,
  updateExtensionVersion,
  isValidVersion,
};
