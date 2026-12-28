import { useCallback, useEffect, useRef } from 'react';
import { Alert } from 'react-native';
import type { Writes } from './types';
import { MAYBE, useWrite } from './write';

export function useWriteHere<P extends keyof Writes>(path: P, then?: (asked: Omit<Writes[P]['sends'], 'key'>, done: boolean) => void) {
  type B = Omit<Writes[P]['sends'], 'key'>;
  const { now, run, clear } = useWrite(path);
  const last = useRef<B | null>(null);
  const going = useRef(false);
  const press = useCallback(
    async (what: B): Promise<Writes[P]['hears'] | null> => {
      if (going.current) {
        Alert.alert('One moment', 'The last change is still being sent. Press it again after that.');
        return null;
      }
      going.current = true;
      last.current = what;
      let said: Writes[P]['hears'] | null = null;
      try {
        said = await run(what);
        return said;
      } finally {
        going.current = false;
        then?.(what, !!said);
      }
    },
    [run, then],
  );
  useEffect(() => {
    if (now.state === 'refused') Alert.alert(now.moved ? 'It changed meanwhile' : 'Not done', now.says, [{ text: 'OK', onPress: clear }]);
    if (now.state === 'unsure') Alert.alert(MAYBE, now.says, [{ text: 'OK', onPress: clear }]);
    if (now.state === 'unheard')
      Alert.alert('No answer', now.says, [
        { text: 'Close', style: 'cancel', onPress: clear },
        { text: 'Try again', onPress: () => void (last.current && press(last.current)) },
      ]);
  }, [now, press, clear]);
  return { busy: now.state === 'sending', press };
}
