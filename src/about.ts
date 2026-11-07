// Every name and link the About page shows. A company rename is one edit here;
// the sentences around them are in src/i18n.
import libraries from './libraries.generated.json';

export const about = {
  appName: 'OLUZA Shell',
  developer: 'Saleh Almalki',
  company: 'OLUZA Digital',
  releasesUrl: 'https://github.com/saleh0x1/oluza-shell-releases/releases',
  securityUrl: 'https://github.com/saleh0x1/oluza-shell-releases/security',
  credits: [
    { name: 'Space Grotesk', detail: 'about.credits.spaceGrotesk' },
    { name: 'IBM Plex Sans Arabic', detail: 'about.credits.plexArabic' },
    { name: 'xterm.js', detail: 'about.credits.xterm' },
    { name: 'Tauri', detail: 'about.credits.tauri' },
    { name: 'Lucide', detail: 'about.credits.lucide' },
  ],
} as const;

export interface Library {
  name: string;
  version: string;
  license: string;
  kind: 'npm' | 'rust';
}

export const openSourceLibraries: Library[] = libraries as Library[];
