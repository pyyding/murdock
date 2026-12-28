import { useFocusEffect } from 'expo-router';
import { useCallback } from 'react';

export function useLive(going: boolean, reload: () => void) {
  useFocusEffect(
    useCallback(() => {
      if (!going) return;
      const t = setInterval(reload, 10_000);
      return () => clearInterval(t);
    }, [going, reload]),
  );
}
