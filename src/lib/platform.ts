// What the UI calls the machine it runs on, and how it writes its keys. The app runs on
// macOS and on Windows; the wording was written for the Mac, and this file holds every
// word that differs.

/** WebView2 on Windows names the system in its user agent. Anything else reads as a Mac, which is also what tests see. */
export function isWindowsAgent(userAgent: string): boolean {
  return /\bWindows\b/.test(userAgent);
}

export const IS_WINDOWS = typeof navigator !== 'undefined' && isWindowsAgent(navigator.userAgent ?? '');

/** The system's name: "macOS" or "Windows". */
export const OS = IS_WINDOWS ? 'Windows' : 'macOS';
/** The machine, mid-sentence: "this Mac" or "this PC". */
export const THIS_MACHINE = IS_WINDOWS ? 'this PC' : 'this Mac';
/** The machine, starting a sentence or as a title: "This Mac" or "This PC". */
export const THIS_MACHINE_TITLE = IS_WINDOWS ? 'This PC' : 'This Mac';
/** Where files are shown: "Finder" or "File Explorer". */
export const FILE_MANAGER = IS_WINDOWS ? 'File Explorer' : 'Finder';

/**
 * A key hint written the Mac way ("⌘K", "⌥⌘S", "⌘⌫") as this system writes it. On
 * Windows the same keys are Ctrl and Alt, spelled out and joined with "+".
 */
export function keysFor(hint: string, windows: boolean): string {
  if (!windows) return hint;
  return hint.replace(/[⌘⌥⌫][⌘⌥⌫A-Za-z0-9,]*/g, (keys) => {
    const parts: string[] = [];
    if (keys.includes('⌘')) parts.push('Ctrl');
    if (keys.includes('⌥')) parts.push('Alt');
    for (const key of keys.replace(/[⌘⌥]/g, '')) parts.push(key === '⌫' ? 'Backspace' : key);
    return parts.join('+');
  });
}

/** A key hint as this system writes it. Text around the keys is kept, so a whole sentence can be passed. */
export function keys(hint: string): string {
  return keysFor(hint, IS_WINDOWS);
}

/**
 * `path` with a leading `~` replaced by the home folder. On Windows `~\\` counts as well
 * as `~/`, since paths are written with either slash there, and the home folder may end
 * in either.
 */
export function expandHomePath(path: string, home: string, windows: boolean): string {
  if (path !== '~' && !path.startsWith('~/') && !(windows && path.startsWith('~\\'))) return path;
  return home.replace(/[\\/]+$/, '') + path.slice(1);
}

/** True when the path is written as a folder: it ends in a slash, of either kind on Windows. */
export function endsLikeFolder(path: string, windows: boolean): boolean {
  return path.endsWith('/') || (windows && path.endsWith('\\'));
}

/**
 * The architecture a release download is for, the way its system names it. Mac zips are
 * named after Node's architecture names, which Apple calls Apple silicon and Intel;
 * Windows ones carry the system in front (`windows-x64`), and Windows says ARM64 and x64.
 */
export function archLabel(arch: string): string {
  switch (arch) {
    case 'arm64':
      return 'Apple silicon';
    case 'x64':
      return 'Intel';
    case 'windows-arm64':
      return 'ARM64';
    case 'windows-x64':
      return 'x64';
    default:
      return arch;
  }
}

/** A path inside the home folder reads better from `~`: "~/Downloads/x.zip", or "~\\Downloads\\x.zip" on Windows. */
export function homeRelative(path: string): string {
  return path.replace(/^\/Users\/[^/]+\//, '~/').replace(/^[A-Za-z]:\\Users\\[^\\]+\\/, '~\\');
}
