/** Getting a finished thumbnail out of the webview: into the cache (for uploads) and to a file of the user's choice. */
import { invoke } from '@tauri-apps/api/core';
import { save } from '@tauri-apps/plugin-dialog';
import { toHubError } from '../../../../lib/hub';

/** Stores the encoded image in the app cache and returns the local path (content-addressed). */
export async function storeImage(blob: Blob): Promise<string> {
  try {
    return await invoke<string>('save_generated_image', new Uint8Array(await blob.arrayBuffer()));
  } catch (err) {
    throw toHubError(err);
  }
}

/** Asks for a target file and copies the stored image there. Returns false when the user cancelled. */
export async function saveImageAs(path: string, type: 'png' | 'jpeg', name: string): Promise<boolean> {
  const ext = type === 'png' ? 'png' : 'jpg';
  const target = await save({ defaultPath: `${name}.${ext}`, filters: [{ name: type === 'png' ? 'PNG-Bild' : 'JPEG-Bild', extensions: [ext] }] });
  if (!target) return false;
  try {
    await invoke('export_generated_image', { source: path, target });
  } catch (err) {
    throw toHubError(err);
  }
  return true;
}

/** File name from a title (letters, digits, dashes). */
export function slug(title: string): string {
  const s = title
    .toLowerCase()
    .normalize('NFKD')
    .replace(/[̀-ͯ]/g, '')
    .replace(/ß/g, 'ss')
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 50);
  return s || 'thumbnail';
}
