import { reloadAppAsync } from 'expo';
import type { ErrorBoundaryProps } from 'expo-router';
import * as SplashScreen from 'expo-splash-screen';
import { useEffect } from 'react';
import { StyleSheet, Text, View } from 'react-native';
import { fell } from '@/api/crash';
import { Action } from './Action';
import { c } from './theme';

export function Broke({ error }: ErrorBoundaryProps) {
  useEffect(() => {
    fell(error);
    SplashScreen.hideAsync();
  }, [error]);
  return (
    <View style={styles.page}>
      <Text accessibilityRole="header" style={styles.title}>Murdock had a problem</Text>
      <Text style={styles.note}>The page could not be shown. What you were writing is kept.</Text>
      <Action label="Try again" onPress={() => reloadAppAsync()} />
    </View>
  );
}

const styles = StyleSheet.create({
  page: { flex: 1, justifyContent: 'center', gap: 12, padding: 24, backgroundColor: c.page },
  title: { fontSize: 22, lineHeight: 28, fontWeight: '700', color: c.text },
  note: { fontSize: 17, lineHeight: 24, color: c.text2, marginBottom: 8 },
});
