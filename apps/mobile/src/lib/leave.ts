import { useNavigation } from 'expo-router';
import { useCallback, useEffect, useRef } from 'react';

export function useLeave() {
  const navigation = useNavigation();
  const here = useRef(true);
  useEffect(() => {
    here.current = true;
    return () => void (here.current = false);
  }, []);
  const still = useCallback(() => here.current && navigation.isFocused(), [navigation]);
  const leave = useCallback(() => {
    if (still()) navigation.goBack();
  }, [still, navigation]);
  return { still, leave };
}
