import type { ImagePickerOptions } from 'expo-image-picker';

export const reEncodesWithoutLocation = { mediaTypes: ['images'], quality: 0.9, base64: true } satisfies ImagePickerOptions;
