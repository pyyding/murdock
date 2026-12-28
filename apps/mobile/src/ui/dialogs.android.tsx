import type { ReactNode } from 'react';
import { Modal, Pressable, ScrollView, StyleSheet, Text, View, type ActionSheetIOSOptions } from 'react-native';
import { store } from '@/lib/store';
import { c, tones } from './theme';

// Android alerts stop at three choices.
const dialog = store<ReactNode>(null);
const close = () => dialog.set(null);
export const open = (body: ReactNode) => dialog.set(body);

export function Dialogs() {
  const body = dialog.useNow();
  if (!body) return null;
  return (
    <Modal transparent onRequestClose={close} animationType="fade">
      <View style={styles.center}>
        <Pressable style={StyleSheet.absoluteFill} accessibilityLabel="Cancel" onPress={close} />
        <ScrollView style={styles.box} keyboardShouldPersistTaps="handled">{body}</ScrollView>
      </View>
    </Modal>
  );
}

export function Choice({ children, onPress, grave, selected }: {
  children: ReactNode; onPress: () => void; grave?: boolean; selected?: boolean;
}) {
  return (
    <Pressable accessibilityRole="button" accessibilityState={{ selected }} android_ripple={{ color: c.fill }}
      style={styles.option} onPress={() => { close(); onPress(); }}>
      <Text style={{ color: grave ? tones.bad : c.text, fontSize: 16 }}>{selected ? '✓  ' : ''}{children}</Text>
    </Pressable>
  );
}

export function showOptions({ title, message, options, destructiveButtonIndex }: ActionSheetIOSOptions, choose: (index: number) => void) {
  open(<>
    {title ? <Text style={styles.title}>{title}</Text> : null}
    {message ? <Text style={styles.message}>{message}</Text> : null}
    {options.map((label, i) => <Choice key={i} grave={i === destructiveButtonIndex} onPress={() => choose(i)}>{label}</Choice>)}
  </>);
}

const styles = StyleSheet.create({
  center: { flex: 1, backgroundColor: c.shade, alignItems: 'center', justifyContent: 'center', padding: 32 },
  box: { width: '100%', maxWidth: 480, flexGrow: 0, backgroundColor: c.card, borderRadius: 24, paddingVertical: 12 },
  option: { minHeight: 48, paddingHorizontal: 20, justifyContent: 'center' },
  title: { padding: 20, color: c.text, fontSize: 20, fontWeight: '600' },
  message: { marginHorizontal: 20, marginBottom: 12, color: c.text, fontSize: 16 },
});
