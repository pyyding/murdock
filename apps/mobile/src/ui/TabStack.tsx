import { android } from '@/ui/device';
import { Stack } from 'expo-router';
import { c } from '@/ui/theme';

export function TabStack(options: { title?: string; headerBackTitle?: string; headerLargeTitle?: boolean }) {
  return (
    <Stack screenOptions={{ headerTintColor: c.ink as string }}>
      <Stack.Screen name="index" options={{ title: '', headerTransparent: !android, ...options }} />
    </Stack>
  );
}
