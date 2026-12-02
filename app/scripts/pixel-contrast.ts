import type { Page } from '../.exact/node_modules/playwright-core';

export async function sampleContrast(page: Page, path: string) {
  const regions = await page.evaluate(() => {
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    const rects = [];
    while (walker.nextNode()) {
      const node = walker.currentNode;
      if (!node.textContent?.trim() || !node.parentElement || node.parentElement.closest('script,style')) continue;
      const style = getComputedStyle(node.parentElement);
      if (style.visibility !== 'visible') continue;
      const range = document.createRange();
      range.selectNodeContents(node);
      const size = parseFloat(style.fontSize);
      const target = size >= 24 || (size >= 18.67 && Number(style.fontWeight) >= 700) ? 3 : 4.5;
      for (const rect of range.getClientRects()) {
        if (rect.right <= 0 || rect.bottom <= 0 || rect.left >= innerWidth || rect.top >= innerHeight) continue;
        rects.push({ text: node.textContent.trim().slice(0, 60), x0: Math.max(0, Math.floor(rect.left)),
          x1: Math.min(innerWidth, Math.ceil(rect.right)), y0: Math.max(0, Math.floor(rect.top)),
          y1: Math.min(innerHeight, Math.ceil(rect.bottom)), target });
      }
    }
    return rects;
  });
  const image = await page.screenshot({ path: path + '-ink.png', scale: 'css' });
  const hidden = await page.addStyleTag({ content: '* { -webkit-text-fill-color:transparent!important; text-shadow:none!important }' });
  const backing = await page.screenshot({ path: path + '-background.png', scale: 'css' }).finally(() => hidden.evaluate(el => el.remove()));
  return await page.evaluate(async ({ image, backing, regions }) => {
    async function decode(data: string) {
      const bytes = Uint8Array.from(atob(data), character => character.charCodeAt(0));
      const bitmap = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
      const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
      const ctx = canvas.getContext('2d')!;
      ctx.drawImage(bitmap, 0, 0);
      return ctx.getImageData(0, 0, canvas.width, canvas.height);
    }
    const ink = await decode(image);
    const surface = await decode(backing);
    const light = (pixels: Uint8ClampedArray, offset: number) => {
      const channel = (byte: number) => {
        const c = byte / 255;
        return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
      };
      return 0.2126 * channel(pixels[offset]) + 0.7152 * channel(pixels[offset + 1]) + 0.0722 * channel(pixels[offset + 2]);
    };
    return regions.map(({ text, x0, x1, y0, y1, target }) => {
      let best = 1;
      let changed = 0;
      for (let y = y0; y < y1; y++) {
        for (let x = x0; x < x1; x++) {
          const offset = (y * ink.width + x) * 4;
          const a = light(ink.data, offset);
          const b = light(surface.data, offset);
          if (Math.abs(a - b) < 0.008) continue;
          changed++;
          best = Math.max(best, (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05));
        }
      }
      return { text, contrast: Math.round(best * 100) / 100, target, changedPixels: changed };
    });
  }, { image: image.toString('base64'), backing: backing.toString('base64'), regions });
}
