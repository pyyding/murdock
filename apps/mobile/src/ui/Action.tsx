import { ActivityIndicator, Pressable, StyleSheet, Text, type ColorValue } from 'react-native';
import { Button, Host } from '@/ui/controls';
import { buttonBorderShape, buttonStyle, controlSize, disabled, font, foregroundStyle, frame, opacity, tint } from '@expo/ui/swift-ui/modifiers';
import { Text as NativeText } from '@/ui/controls';
import { c } from './theme';

const nothing = () => {};

export function Action({ label, onPress, color, off, busy, doing = 'Working…', quiet }: {
  label: string; onPress: () => void; color?: ColorValue; off?: boolean; busy?: boolean; doing?: string; quiet?: boolean;
}) {
  return (
    <Host matchContents={{ vertical: true }} style={styles.wide}>
      <Button
        onPress={busy ? nothing : onPress}
        modifiers={[
          buttonStyle(quiet ? 'bordered' : 'borderedProminent'),
          buttonBorderShape('capsule'),
          controlSize('large'),
          tint((color ?? c.ink) as any),
          disabled(!!off && !busy),
          opacity(busy ? 0.8 : 1),
        ]}>
        <NativeText
          modifiers={[
            font({ textStyle: 'headline' }),
            frame({ maxWidth: Infinity }),
            ...(off && !busy ? [foregroundStyle(c.text2 as any)] : quiet ? [] : [foregroundStyle((color ? c.onGo : c.onInk) as any)]),
          ]}>
          {busy ? doing : label}
        </NativeText>
      </Button>
    </Host>
  );
}

export function Word({ label, onPress, busy, tone, small }: { small?: boolean; label: string; onPress: () => void; busy?: boolean; tone?: ColorValue }) {
  return (
    <Pressable accessibilityRole="button" disabled={busy} hitSlop={12} onPress={onPress} style={({ pressed }) => pressed && styles.pressed}>
      {busy ? <ActivityIndicator size="small" /> : <Text style={[styles.word, small && styles.small, tone ? { color: tone } : null]}>{label}</Text>}
    </Pressable>
  );
}

const styles = StyleSheet.create({
  wide: { width: '100%' },
  word: { fontSize: 15, lineHeight: 20, fontWeight: '500', color: c.link },
  small: { fontSize: 13, lineHeight: 18 },
  pressed: { opacity: 0.5 },
});
