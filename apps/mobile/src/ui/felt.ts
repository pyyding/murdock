import * as Haptics from 'expo-haptics';

/** The tap in the hand that says whether it was sent. */
export const felt = (ok: boolean) =>
  void Haptics.notificationAsync(ok ? Haptics.NotificationFeedbackType.Success : Haptics.NotificationFeedbackType.Error).catch(() => {});
