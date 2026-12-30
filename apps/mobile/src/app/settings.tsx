import { authentication } from '@/ui/device';
import { Button, Image, LabeledContent, Section, Spacer, Stepper, Toggle } from '@/ui/controls';
import Constants from 'expo-constants';
import { Stack, useRouter } from '@/ui/navigation';
import { Alert } from 'react-native';
import { useRef, useState } from 'react';
import { forget, machine, machines, pair, turnTo } from '@/api/machine';
import { clearReads } from '@/api/read';
import { clearUnheard } from '@/api/write';
import { pairLink } from '@/api/wire';
import { clearDrafts } from '@/lib/drafts';
import { newIssue } from '@/lib/issue';
import { prefs, setFaceId, setPrefs } from '@/lib/prefs';
import { clearVisits } from '@/lib/seen';
import { openIssue, thisApp } from '@/ui/issue';
import { Page, Press, T } from '@/ui/native';
import { c, codeSize, tones } from '@/ui/theme';

const REAL = __DEV__ ? pairLink(process.env.EXPO_PUBLIC_REAL ?? '') : null;
const PRESSES = 5;

export default function Settings() {
  const router = useRouter();
  const m = machine.useNow();
  const { of } = machines.useNow();
  const { dev, faceId, branches, codeUpright, codeSideways } = prefs.useNow();
  const last = of.length < 2;
  const unpair = () =>
    m &&
    Alert.alert(
      `Unpair ${m.name}?`,
      `This phone forgets the computer and everything it read from it${last ? ', and drops what you wrote and did not send' : ''}. To pair again you scan a new code.`,
      [
        { text: 'Cancel', style: 'cancel' },
        {
          text: 'Unpair',
          style: 'destructive',
          onPress: async () => {
            clearReads(m.id);
            if (last) {
              clearDrafts();
              clearUnheard();
              clearVisits();
            }
            await forget(m.id);
          },
        },
      ],
    );
  const issue = async (form: 'bug' | 'idea') => {
    if (!(await openIssue(newIssue(form, thisApp)))) Alert.alert('No browser opened', 'This phone would not open GitHub.');
  };
  const turn = async (id: string) => {
    if (id === m?.id) return;
    await turnTo(id);
    router.dismissAll();
  };
  // The switch turns under the finger, so one that was not allowed is drawn anew.
  const [asked, setAsked] = useState(0);
  const presses = useRef(0);
  const [turning, setTurning] = useState(false);
  const real = REAL && of.find((x) => x.url === REAL.url);
  const readReal = async (on: boolean) => {
    if (!REAL || turning) return;
    setTurning(true);
    try {
      if (!on) {
        const other = of.find((x) => x.url !== REAL.url);
        if (other) await turnTo(other.id);
        else return Alert.alert('No other computer', 'Pair one first, then turn this off.');
      } else if (real) await turnTo(real.id);
      else await pair(REAL);
      router.dismissAll();
    } catch (e) {
      Alert.alert('Not turned on', `${(e as Error).message}\n\nThe code in this build works once. Run the share again for a new one.`);
    } finally {
      setTurning(false);
    }
  };
  return (
    <>
      <Stack.Toolbar placement="right">
        <Stack.Toolbar.Button icon="checkmark" accessibilityLabel="Done" variant="prominent" tintColor={c.ink} onPress={() => router.back()} />
      </Stack.Toolbar>
      <Page>
        <Section title="Computers" footer={last ? undefined : <T as="footnote" color={c.text2}>This phone reads one at a time.</T>}>
          {of.map((x) => (
            <Press key={x.id} on={x.id === m?.id} onPress={() => turn(x.id)}>
              <Image systemName={x.id === m?.id ? 'checkmark.circle.fill' : 'circle'} size={20} color={x.id === m?.id ? tones.good : c.text3} />
              <T>{x.name}</T>
            </Press>
          ))}
          <Button label="Add a computer" onPress={() => router.push('/add')} />
        </Section>
        <Section
          title={m?.name}
          footer={<T as="footnote" color={c.text2}>{m?.canAct ? 'This phone may comment, answer reviews, push and merge.' : 'This phone may only read. To let it write, unpair and pair again with --act.'}</T>}>
          <LabeledContent label="Address"><T color={c.text2} lines={1}>{(m?.url ?? '').replace(/^https?:\/\//, '')}</T></LabeledContent>
        </Section>
        <Section footer={<T as="footnote" color={c.text2}>Before a merge, a push or anything else that moves a branch.</T>}>
          <Toggle key={asked} label={authentication} isOn={faceId} onIsOnChange={(on: boolean) => void setFaceId(on).finally(() => setAsked((n) => n + 1))} />
        </Section>
        <Section footer={<T as="footnote" color={c.text2}>Lists branches without a pull request, and suggests one for new work. Only on this phone.</T>}>
          <Toggle label="Show branches" isOn={branches} onIsOnChange={(on: boolean) => setPrefs({ branches: on })} />
        </Section>
        <Section title="Code size">
          <Stepper label={`Upright  ${codeUpright}`} value={codeUpright} min={codeSize.least} max={codeSize.most} step={0.5} onValueChange={(n: number) => setPrefs({ codeUpright: n })} />
          <Stepper label={`Sideways  ${codeSideways}`} value={codeSideways} min={codeSize.least} max={codeSize.most} step={0.5} onValueChange={(n: number) => setPrefs({ codeSideways: n })} />
        </Section>
        <Section footer={<T as="footnote" color={c.text2}>Opens a new issue on GitHub, which is public.</T>}>
          <Button label="Report a problem" onPress={() => issue('bug')} />
          <Button label="Suggest an idea" onPress={() => issue('idea')} />
        </Section>
        <Section>
          <Press onPress={() => REAL && ++presses.current % PRESSES === 0 && setPrefs({ dev: !dev })}>
            <T>Version</T>
            <Spacer />
            <T color={c.text2}>{Constants.expoConfig?.version ?? ''}</T>
          </Press>
        </Section>
        {dev && REAL ? (
          <Section title="Developer" footer={<T as="footnote" color={c.text2}>The repositories open on the computer this app came from. It can only read them.</T>}>
            <Toggle label="Real repositories" isOn={!!real && real.id === m?.id} onIsOnChange={readReal} />
          </Section>
        ) : null}
        {m ? <Section><Button label={`Unpair ${m.name}`} role="destructive" onPress={unpair} /></Section> : null}
      </Page>
    </>
  );
}
