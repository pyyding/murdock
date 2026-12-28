import { Platform, Share } from 'react-native';

export const android = Platform.OS === 'android';
export const phone = android ? 'Android' : 'iPhone';
export const authentication = android ? 'Ask for device unlock' : 'Ask for Face ID';
export const cameraSettings = android ? 'Settings' : "the iPhone's Settings";
export const keyboard = android ? undefined : 'padding';
export const shareLink = (url: string) => Share.share(android ? { message: url } : { url });
export { showOptions, Dialogs } from './dialogs';
