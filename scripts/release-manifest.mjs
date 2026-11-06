// The update manifest `npm run release` publishes as latest.json.
export const RELEASES = 'https://github.com/saleh0x1/oluza-shell-releases';

/** GitHub turns a space in an asset's name into a dot, so the name starts that way. */
export function assetName(version) {
  return `OLUZA.Shell_${version}_x64-setup.exe`;
}

export function manifest({ version, notes, signature, date }) {
  if (!/^\d+\.\d+\.\d+$/.test(version))
    throw new Error(`Not a release version: ${version}`);
  return {
    version,
    notes,
    pub_date: date.toISOString(),
    platforms: {
      'windows-x86_64': {
        signature,
        url: `${RELEASES}/releases/download/v${version}/${assetName(version)}`,
      },
    },
  };
}

/** The text of `## 1.0.0` or `## [1.0.0]` in a changelog, or null. */
export function notesFrom(changelog, version) {
  const lines = changelog.split(/\r?\n/);
  const heading = new RegExp(
    `^## \\[?${version.replaceAll('.', '\\.')}\\]?(\\s|$)`,
  );
  const start = lines.findIndex((line) => heading.test(line));
  if (start < 0) return null;
  const rest = lines.slice(start + 1);
  const end = rest.findIndex((line) => line.startsWith('## '));
  const text = (end < 0 ? rest : rest.slice(0, end)).join('\n').trim();
  return text || null;
}
