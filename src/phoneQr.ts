/** The pairing QR code, taken out of the SVG the app makes so it can be drawn
    as plain elements: the page's policy allows no `data:` images, and the
    markup is never inserted as HTML. Anything unexpected gives `null`. */
export interface Qr {
  size: number;
  path: string;
}

export function parseQr(svg: string): Qr | null {
  const box = /viewBox="0 0 (\d{1,4}) (\d{1,4})"/.exec(svg);
  const path = /<path fill="#000" d="([MhvHVLlZz\d .,-]{1,200000})"/.exec(svg);
  if (!box || !path || box[1] !== box[2]) return null;
  return { size: Number(box[1]), path: path[1] };
}
