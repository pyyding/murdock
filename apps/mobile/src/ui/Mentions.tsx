import { Pressable, ScrollView, StyleSheet, Text } from 'react-native';
import { useRead } from '@/api/read';
import type { MemberRow } from '@/api/types';
import { fitting, mentioning, withName } from '@/lib/mention';
import { query } from '@/api/wire';
import { c } from './theme';

export function Mentions({ repo, text, caret, onPick }: { repo: string; text: string; caret: number; onPick: (text: string, caret: number) => void }) {
  const at = mentioning(text, caret);
  const members = useRead<MemberRow[]>(at ? `/v1/members${query({ repo })}` : null);
  const names = at && members.data ? fitting(members.data.map((m) => m.name), at.find) : [];
  if (!at || !names.length) return null;
  return (
    <ScrollView horizontal keyboardShouldPersistTaps="always" showsHorizontalScrollIndicator={false} contentContainerStyle={styles.all}>
      {names.slice(0, 20).map((name) => (
        <Pressable
          key={name}
          accessibilityRole="button"
          accessibilityLabel={`Mention ${name}`}
          onPress={() => {
            const next = withName(text, caret, at.from, name);
            onPick(next.text, next.caret);
          }}
          style={({ pressed }) => [styles.one, pressed && styles.pressed]}>
          <Text style={styles.name}>{name}</Text>
        </Pressable>
      ))}
    </ScrollView>
  );
}

const styles = StyleSheet.create({
  all: { gap: 8 },
  one: { minHeight: 36, justifyContent: 'center', paddingHorizontal: 14, borderRadius: 18, backgroundColor: c.fill },
  pressed: { opacity: 0.5 },
  name: { fontSize: 15, lineHeight: 20, fontWeight: '500', color: c.text },
});
