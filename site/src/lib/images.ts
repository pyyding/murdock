import type { ImageTransform, LocalImageService } from 'astro';
import sharp from 'astro/assets/services/sharp';

const asTaken = (t: ImageTransform): ImageTransform => {
  if (typeof t.src === 'string' || t.src.format !== 'webp' || t.background) return t;
  if (t.width !== undefined && t.width !== t.src.width) return t;
  return { ...t, format: 'webp' };
};

const asked = new WeakMap<ImageTransform, ImageTransform['format']>();

const service: LocalImageService = {
  ...sharp,
  async validateOptions(options, config, logger) {
    const valid = await sharp.validateOptions!(options, config, logger);
    const taken = asTaken(valid);
    if (taken !== valid) asked.set(taken, valid.format);
    return taken;
  },
  async getSrcSet(options, config, logger) {
    return (await sharp.getSrcSet!(options, config, logger)).map((set) => {
      const transform = asTaken(asked.has(options) ? { ...set.transform, format: asked.get(options) } : set.transform);
      return { ...set, transform, attributes: transform.format ? { ...set.attributes, type: `image/${transform.format}` } : {} };
    });
  },
  async transform(input, transform, config, logger) {
    const { format, width } = await (await import('sharp')).default(input).metadata();
    if (transform.format === 'webp' && format === 'webp' && (!transform.width || transform.width === width) && !transform.background) {
      return { data: input, format: 'webp' };
    }
    return sharp.transform(input, transform, config, logger);
  },
};

export default service;
