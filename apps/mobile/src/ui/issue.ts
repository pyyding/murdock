import Constants from 'expo-constants';
import { Linking, Platform } from 'react-native';
import type { App } from '@/lib/issue';
import { android } from './device';

export const thisApp: App = {
  version: Constants.expoConfig?.version ?? '',
  system: android ? `Android API ${Platform.Version}` : `iOS ${Platform.Version}`,
};

/** Whether there was a browser to open it in. */
export const openIssue = (url: string) => Linking.openURL(url).then(() => true, () => false);
