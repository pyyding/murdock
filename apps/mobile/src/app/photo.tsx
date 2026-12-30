import { keyboard } from '@/ui/device';
import { Image } from 'expo-image';
import * as Picker from 'expo-image-picker';
import { reEncodesWithoutLocation } from '@/lib/photo';
import { Stack, useLocalSearchParams } from '@/ui/navigation';
import { useState } from 'react';
import { Alert, KeyboardAvoidingView, Pressable, StyleSheet, Switch, Text, TextInput, View } from 'react-native';
import { machine } from '@/api/machine';
import { touched, useRead } from '@/api/read';
import type { Change } from '@/api/types';
import { useWrite } from '@/api/write';
import { apart } from '@/lib/apart';
import { useLeave } from '@/lib/leave';
import { about, targetOf } from '@/lib/target';
import { CloseButton } from '@/ui/CloseButton';
import { felt } from '@/ui/felt';
import { Problem } from '@/ui/Problem';
import { Scroll } from '@/ui/Scroll';
import { Told, type Said } from '@/ui/Told';
import { c } from '@/ui/theme';

const MOST = 14 * 1024 * 1024;

type Photo = { uri: string; name: string; data: string; width: number; height: number };

function Photo() {
  const target = targetOf(useLocalSearchParams());
  const { leave } = useLeave();
  const ch = useRead<Change>(about('change', target)).data;
  const { now, run, clear } = useWrite('/v1/artifact/add');
  const [photo, setPhoto] = useState<Photo | null>(null);
  const [caption, setCaption] = useState('');
  const [describe, setDescribe] = useState(false);
  const [told, setTold] = useState<Said | null>(null);
  const name = machine.useNow()?.name ?? 'the computer';
  const sending = now.state === 'sending';

  const pick = async () => {
    const said = await Picker.launchImageLibraryAsync(reEncodesWithoutLocation).catch(() => null);
    const it = said?.assets?.[0];
    if (!it) return said ? undefined : Alert.alert('Could not open your photos');
    const reEncodedWithoutLocation = it.base64;
    if (!reEncodedWithoutLocation || reEncodedWithoutLocation.length > MOST) return Alert.alert('That picture is too large', 'A picture can be about 10 MB.');
    clear();
    setPhoto({ uri: it.uri, name: `${(it.fileName ?? 'photo').replace(/\.\w+$/, '')}.jpg`, data: reEncodedWithoutLocation, width: it.width, height: it.height });
  };
  const save = async () => {
    if (!photo) return;
    const said = await run({ repo: target.repo, pr: target.pr ? Number(target.pr) : null, branch: target.branch ?? null, name: photo.name, data: photo.data, caption: caption.trim() || null, describe });
    felt(!!said);
    if (!said) return;
    touched([about('change', target)]);
    if (said.waits) setTold({ title: 'Kept, but not in the description yet', says: said.waits });
    else leave();
  };

  if (told) return <Told {...told} onDone={leave} />;
  return (
    <>
      <CloseButton />
      <Stack.Toolbar placement="right">
        <Stack.Toolbar.Button icon="checkmark" accessibilityLabel={now.state === 'unheard' ? 'Try again' : 'Add'} variant="prominent" tintColor={c.ink} disabled={!photo || sending || now.state === 'done'} onPress={save} />
      </Stack.Toolbar>
      <KeyboardAvoidingView behavior={keyboard} style={styles.fill}>
        <Scroll keyboardShouldPersistTaps="handled" contentContainerStyle={styles.page}>
          <Problem now={now} />
          <Pressable accessibilityRole="button" accessibilityLabel={photo ? 'Choose another photo' : 'Choose a photo'} disabled={sending} onPress={pick} style={({ pressed }) => [styles.well, pressed && styles.pressed]}>
            {photo ? <Image source={photo.uri} contentFit="contain" style={styles.picture} /> : <Text style={styles.choose}>Choose a photo</Text>}
          </Pressable>
          <TextInput editable={!sending} value={caption} onChangeText={setCaption} placeholder="What it shows" placeholderTextColor={c.text2 as string} accessibilityLabel="Caption" style={styles.field} />
          {ch?.can.words ? (
            <View style={styles.row}>
              <Text style={styles.label}>Include in description</Text>
              <Switch accessibilityLabel="Include in description" disabled={sending} value={describe} onValueChange={setDescribe} />
            </View>
          ) : null}
          <Text style={styles.note}>
            {sending ? 'Sending…' : describe ? 'Everybody who can read the pull request sees it.' : `Saved with this change on ${name}.`}
          </Text>
        </Scroll>
      </KeyboardAvoidingView>
    </>
  );
}

export default apart(Photo);

const styles = StyleSheet.create({
  fill: { flex: 1 },
  page: { paddingVertical: 16, gap: 12 },
  well: { height: 220, borderRadius: 14, backgroundColor: c.fill, alignItems: 'center', justifyContent: 'center', overflow: 'hidden' },
  pressed: { opacity: 0.6 },
  picture: { width: '100%', height: '100%' },
  choose: { fontSize: 17, lineHeight: 22, fontWeight: '500', color: c.link },
  field: { fontSize: 17, height: 50, paddingHorizontal: 14, borderRadius: 12, backgroundColor: c.fill, color: c.text },
  row: { flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', gap: 12 },
  label: { flex: 1, fontSize: 17, lineHeight: 22, color: c.text },
  note: { fontSize: 13, lineHeight: 18, color: c.text2 },
});
