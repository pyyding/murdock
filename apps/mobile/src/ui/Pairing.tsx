import { useBack } from '@/ui/useBack';
import { keyboard, cameraSettings } from '@/ui/device';
import { CameraView, useCameraPermissions } from 'expo-camera';
import { Image } from 'expo-image';
import { useLocalSearchParams } from 'expo-router';
import { useRef, useState } from 'react';
import { KeyboardAvoidingView, ScrollView, StyleSheet, Text, TextInput, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { pair } from '@/api/machine';
import { address, pairLink, Refused, type PairLink } from '@/api/wire';
import { Action, Word } from '@/ui/Action';
import { felt } from '@/ui/felt';
import { c, mono, tones } from '@/ui/theme';

export function Pairing({ done }: { done?: () => void }) {
  const given = useLocalSearchParams<{ url?: string; code?: string }>();
  const insets = useSafeAreaInsets();
  const [height, setHeight] = useState(0);
  const [allowed, allow] = useCameraPermissions();
  const [way, setWay] = useState<'start' | 'scan' | 'type'>(given.url ? 'type' : 'start');
  useBack(way === 'start' ? null : () => setWay('start'));
  const [url, setUrl] = useState(given.url ?? '');
  const [code, setCode] = useState(given.code ?? '');
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const scanned = useRef('');

  const connect = async (link: PairLink) => {
    if (busy) return;
    setBusy(true);
    setProblem(null);
    try {
      await pair(link);
      felt(true);
      done?.();
    } catch (e) {
      setProblem(
        e instanceof Refused
          ? e.message
          : `Nothing answered at ${link.url}. Check that the computer is serving and that Tailscale is on, here and there.`,
      );
      setWay((w) => (w === 'scan' ? 'start' : w));
    } finally {
      setBusy(false);
    }
  };
  const typed = () => {
    const whole = pairLink(url) ?? pairLink(code);
    const at = address(url);
    if (whole) return connect(whole);
    if (!at) return setProblem('That is not an address. It looks like http://100.64.0.2:7457.');
    connect({ url: at, code: code.trim() });
  };

  if (way === 'scan' && allowed?.granted)
    return (
      <View style={styles.camera}>
        <CameraView
          style={StyleSheet.absoluteFill}
          barcodeScannerSettings={{ barcodeTypes: ['qr'] }}
          onBarcodeScanned={({ data }) => {
            const link = pairLink(data);
            if (!link || data === scanned.current) return;
            scanned.current = data;
            connect(link);
          }}
        />
        <View pointerEvents="none" style={styles.frame} />
        <View style={[styles.under, { paddingBottom: insets.bottom + 16 }]}>
          <Text style={styles.hint}>{busy ? 'Connecting…' : 'Point it at the code on your computer'}</Text>
          <Word label="Cancel" tone={c.overCamera} onPress={() => setWay('start')} />
        </View>
      </View>
    );

  return (
    <KeyboardAvoidingView behavior={keyboard} style={styles.page}>
      <ScrollView
        onLayout={(e) => setHeight(e.nativeEvent.layout.height)}
        keyboardShouldPersistTaps="handled"
        contentContainerStyle={[styles.inner, { minHeight: height, paddingTop: insets.top + 24, paddingBottom: insets.bottom + 16 }]}>
        <View style={styles.top}>
          <Image source={require('@/assets/icon.png')} style={styles.icon} accessibilityLabel="Murdock, a dog" />
          <Text accessibilityRole="header" style={styles.title}>{done ? 'Another computer' : 'Reviews and merges, away from the computer'}</Text>
          <Text style={styles.says}>{done ? 'This phone reads one at a time, and you switch between them.' : 'Murdock reads your pull requests from your own computer, so pair the two first.'}</Text>
        </View>
        <View style={styles.bottom}>
          <View style={styles.steps}>
            <Text style={styles.says}>On the computer, run these two:</Text>
            <View style={styles.codeBox}>
              <Text selectable style={styles.code}>murdock serve --tailscale</Text>
              <Text selectable style={styles.code}>murdock machines pair --act</Text>
            </View>
          </View>
          {way === 'type' ? (
            <View style={styles.fields}>
              <TextInput value={url} onChangeText={setUrl} placeholder="Address" accessibilityLabel="Address" autoCapitalize="none" autoCorrect={false} keyboardType="url" placeholderTextColor={c.text2 as string} style={styles.field} />
              <TextInput value={code} onChangeText={setCode} placeholder="Code" accessibilityLabel="Code" autoCapitalize="none" autoCorrect={false} placeholderTextColor={c.text2 as string} style={styles.field} />
            </View>
          ) : null}
          {problem ? <Text accessibilityRole="alert" style={styles.problem}>{problem}</Text> : null}
          {way === 'start' && allowed && !allowed.granted && !allowed.canAskAgain ? (
            <Text style={styles.says}>The camera is off for Murdock. Turn it on in {cameraSettings}, or enter the code.</Text>
          ) : null}
          {way === 'type' ? (
            <Action label="Connect" busy={busy} off={!url.trim() || (!code.trim() && !pairLink(url))} onPress={typed} />
          ) : (
            <Action
              label="Scan code"
              busy={busy}
              onPress={async () => {
                scanned.current = '';
                setProblem(null);
                if (allowed?.granted || (await allow()).granted) setWay('scan');
              }}
            />
          )}
          <View style={styles.other}>
            <Word label={way === 'type' ? 'Scan code' : 'Enter code'} onPress={() => setWay(way === 'type' ? 'start' : 'type')} />
          </View>
        </View>
      </ScrollView>
    </KeyboardAvoidingView>
  );
}

const styles = StyleSheet.create({
  page: { flex: 1, backgroundColor: c.page },
  inner: { paddingHorizontal: 24, justifyContent: 'space-between', gap: 24, width: '100%', maxWidth: 520, alignSelf: 'center' },
  top: { gap: 12 },
  icon: { width: 96, height: 96, borderRadius: 22 },
  title: { fontSize: 32, lineHeight: 38, fontWeight: '700', color: c.text },
  says: { fontSize: 17, lineHeight: 24, color: c.text2 },
  bottom: { gap: 16 },
  steps: { gap: 8 },
  codeBox: { gap: 6, padding: 14, borderRadius: 12, backgroundColor: c.fill },
  code: { fontFamily: mono, fontSize: 14, lineHeight: 20, color: c.text },
  fields: { gap: 10 },
  field: { fontSize: 17, height: 50, paddingHorizontal: 14, borderRadius: 12, backgroundColor: c.fill, color: c.text },
  problem: { fontSize: 15, lineHeight: 21, color: tones.bad },
  other: { alignItems: 'center', paddingVertical: 4 },
  camera: { flex: 1, backgroundColor: c.camera, justifyContent: 'center', alignItems: 'center' },
  frame: { width: 240, height: 240, borderRadius: 28, borderWidth: 3, borderColor: c.overCamera },
  under: { position: 'absolute', left: 0, right: 0, bottom: 0, gap: 18, alignItems: 'center', paddingTop: 20, backgroundColor: c.shade },
  hint: { color: c.overCamera, fontSize: 17, lineHeight: 24 },
});
