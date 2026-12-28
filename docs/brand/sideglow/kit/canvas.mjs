import { createRequire } from 'module';
const canvas = createRequire(import.meta.url)('@napi-rs/canvas');
canvas.GlobalFonts.registerFromPath(new URL('../../../../native/crates/ui/assets/fonts/InterVariable.ttf', import.meta.url).pathname, 'Inter');
export const { createCanvas, loadImage, Path2D, ImageData, GlobalFonts } = canvas;
