import { useFocusEffect } from 'expo-router';
import { useCallback } from 'react';
import { BackHandler } from 'react-native';
import { android } from './device';

export function useBack(cancel: (() => void) | null) {
  useFocusEffect(useCallback(() => {
    if (!android || !cancel) return;
    const sub = BackHandler.addEventListener('hardwareBackPress', () => {
      cancel();
      return true;
    });
    return () => sub.remove();
  }, [cancel]));
}
