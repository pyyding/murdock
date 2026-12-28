import { SafeAreaView } from 'react-native-safe-area-context';
import { android, Dialogs } from '@/ui/device';
import { DarkTheme, DefaultTheme, Stack, ThemeProvider, useRouter, useSegments } from 'expo-router';
import * as SplashScreen from 'expo-splash-screen';
import { useEffect, useRef, useState } from 'react';
import { Appearance, useColorScheme } from 'react-native';
import { crash, loadCrash, watchForCrashes } from '@/api/crash';
import { loadPicks, useHome } from '@/api/home';
import { machine, pair } from '@/api/machine';
import { pairLink } from '@/api/wire';
import { loadUnheard } from '@/api/write';
import { loadDrafts } from '@/lib/drafts';
import { ready as opened } from '@/lib/disk';
import { loadPrefs } from '@/lib/prefs';
import { loadVisits } from '@/lib/seen';
import { GestureHandlerRootView } from 'react-native-gesture-handler';
import { useLargeText } from '@/lib/large';
import { bars, c } from '@/ui/theme';

export { Broke as ErrorBoundary } from '@/ui/Broke';

SplashScreen.preventAutoHideAsync();
watchForCrashes();

async function start() {
  await opened;
  for (const load of [loadPrefs, loadDrafts, loadUnheard, loadPicks, loadVisits, loadCrash]) load();
  const look = __DEV__ ? process.env.EXPO_PUBLIC_LOOK : undefined;
  if (look === 'dark' || look === 'light') Appearance.setColorScheme(look);
  const given = __DEV__ ? pairLink(process.env.EXPO_PUBLIC_PAIR ?? '') : null;
  if (given) await pair(given).catch(() => {});
}

function AskOfCrash() {
  const router = useRouter();
  const [was] = useState(crash.get);
  const asked = useRef(false);
  const can = useHome().data?.can_report ?? false;
  const still = useSegments()[0] === '(tabs)';
  useEffect(() => {
    if (!was || !can || !still || asked.current) return;
    asked.current = true;
    router.push({ pathname: '/report', params: { of: 'crash' } });
  }, [was, can, still, router]);
  return null;
}

function safeScreen({ route, children }: { route: { name: string }; children: React.ReactNode }) {
  if (['(tabs)', 'pair', 'add'].includes(route.name)) return <>{children}</>;
  return <SafeAreaView edges={['bottom']} style={{ flex: 1, backgroundColor: c.page }}>{children}</SafeAreaView>;
}

export default function Root() {
  const dark = useColorScheme() === 'dark';
  const paired = machine.useNow();
  const [ready, setReady] = useState(false);
  useEffect(() => {
    start().finally(() => setReady(true));
  }, []);
  useEffect(() => {
    if (ready) SplashScreen.hideAsync();
  }, [ready]);
  const sheet = {
    presentation: android ? 'modal' as const : 'formSheet' as const,
    sheetGrabberVisible: true,
    sheetAllowedDetents: useLargeText() ? [1] : [0.6, 1],
    contentStyle: { backgroundColor: c.page },
  };
  const base = dark ? DarkTheme : DefaultTheme;
  if (!ready) return null;
  return (
    <GestureHandlerRootView>
      <ThemeProvider value={{ ...base, colors: { ...base.colors, ...(dark ? bars.dark : bars.light) } }}>
        <Stack
          screenOptions={{ headerBackButtonDisplayMode: 'minimal', headerTintColor: c.ink as string }}
          screenLayout={android ? safeScreen : undefined}>
          <Stack.Protected guard={paired !== null}>
            <Stack.Screen name="(tabs)" options={{ headerShown: false }} />
            <Stack.Screen name="change" options={{ title: '' }} />
            <Stack.Screen name="about" options={({ route }) => ({ title: 'Threads', ...((route.params as { over?: string } | undefined)?.over ? { presentation: 'modal' } : {}) })} />
            <Stack.Screen name="file" options={({ route }) => ({ title: '', ...((route.params as { held?: string } | undefined)?.held ? { presentation: 'modal' } : {}) })} />
            <Stack.Screen name="build" options={{ title: '' }} />
            <Stack.Screen name="log" options={{ title: '' }} />
            <Stack.Screen name="assets" options={{ title: 'Assets' }} />
            <Stack.Screen name="artifact" options={{ title: '' }} />
            <Stack.Screen name="shown" options={{ title: '' }} />
            <Stack.Screen name="branches" options={{ title: 'Other branches', headerTransparent: !android }} />
            <Stack.Screen name="settings" options={{ title: 'Settings', presentation: 'modal' }} />
            <Stack.Screen name="add" options={{ title: '', presentation: 'modal', headerTransparent: !android }} />
            <Stack.Screen name="write" options={{ title: '', ...sheet }} />
            <Stack.Screen name="edit" options={{ title: '', ...sheet, sheetAllowedDetents: [1] }} />
            <Stack.Screen name="photo" options={{ title: 'Add a photo', ...sheet, sheetAllowedDetents: [1] }} />
          <Stack.Screen name="people" options={{ title: 'Reviewers', ...sheet }} />
            <Stack.Screen name="task" options={{ title: '', ...sheet }} />
            <Stack.Screen name="confirm" options={{ title: '', ...sheet }} />
            <Stack.Screen name="tree" options={{ title: 'All files' }} />
            <Stack.Screen name="source" options={{ title: '' }} />
            <Stack.Screen name="look" options={{ title: '', ...sheet }} />
            <Stack.Screen name="wrote" options={{ title: 'Who wrote this line', ...sheet }} />
            <Stack.Screen name="report" options={{ title: '', ...sheet, sheetAllowedDetents: [1] }} />
            <Stack.Screen name="verdict" options={{ title: 'Submit review', ...sheet }} />
          </Stack.Protected>
          <Stack.Protected guard={paired === null}>
            <Stack.Screen name="pair" options={{ headerShown: false }} />
          </Stack.Protected>
        </Stack>
        <Dialogs />
        {paired ? <AskOfCrash /> : null}
      </ThemeProvider>
    </GestureHandlerRootView>
  );
}
