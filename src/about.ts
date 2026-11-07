// Every name and link the About page shows. A company rename is one edit here.
import libraries from './libraries.generated.json';

export const about = {
  appName: 'OLUZA Shell',
  developer: 'Saleh Almalki',
  company: 'OLUZA Digital',
  releasesUrl: 'https://github.com/saleh0x1/oluza-shell-releases/releases',
  securityUrl: 'https://github.com/saleh0x1/oluza-shell-releases/security',
  license: 'Copyright © 2026 OLUZA Digital. All rights reserved.',
  licenseNote:
    'OLUZA Shell is provided as is. The open-source libraries below keep their own licenses.',
  credits: [
    {
      name: 'Space Grotesk',
      detail: 'Typeface by Florian Karsten, SIL Open Font License 1.1',
    },
    { name: 'xterm.js', detail: 'The terminal emulator in the window' },
    { name: 'Tauri', detail: 'The desktop shell around the web view' },
    { name: 'Lucide', detail: 'Icons, ISC License' },
  ],
} as const;

export interface Library {
  name: string;
  version: string;
  license: string;
  kind: 'npm' | 'rust';
}

export const openSourceLibraries: Library[] = libraries as Library[];
