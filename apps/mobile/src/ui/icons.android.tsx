import { SymbolView as Symbol, type AndroidSymbol } from 'expo-symbols';
import type { ColorValue, StyleProp, ViewStyle } from 'react-native';
import { stackSymbol } from './stackSymbol';

const icons: Record<string, AndroidSymbol> = {
  xmark: 'close', gearshape: 'settings', checkmark: 'check', plus: 'add', safari: 'open_in_browser',
  'square.and.arrow.up': 'share', 'plus.forwardslash.minus': 'difference',
  'chevron.up': 'expand_less', 'chevron.down': 'expand_more', 'chevron.right': 'chevron_right',
  'arrow.up': 'arrow_upward', 'arrow.down': 'arrow_downward', 'arrow.right': 'arrow_forward',
  'arrow.clockwise': 'refresh', 'arrow.triangle.branch': 'fork_right', 'arrow.triangle.merge': 'merge',
  'arrow.triangle.pull': 'call_split', 'arrow.triangle.2.circlepath': 'sync', 'arrow.up.circle': 'upload',
  'arrow.down.circle': 'download', 'clock.arrow.circlepath': 'history', 'clock.badge.xmark': 'timer_off',
  'arrow.trianglehead.2.clockwise.rotate.90': 'sync', 'arrow.uturn.backward': 'undo',
  'exclamationmark.arrow.trianglehead.2.clockwise.rotate.90': 'warning', 'eye.slash': 'visibility_off',
  [stackSymbol.push]: 'layers', [stackSymbol.stack]: 'layers',
  'checkmark.circle': 'check_circle', 'checkmark.circle.fill': 'check_circle', 'xmark.circle': 'cancel',
  'xmark.circle.fill': 'cancel', 'xmark.octagon.fill': 'error', 'minus.circle.fill': 'do_not_disturb_on',
  'minus.circle': 'remove_circle', 'questionmark.circle': 'help', 'circle.dotted': 'pending',
  circle: 'radio_button_unchecked', 'info.circle': 'info',
  'exclamationmark.triangle': 'warning', 'exclamationmark.triangle.fill': 'warning', 'lock.slash': 'lock_open',
  'wifi.exclamationmark': 'wifi_off', 'doc.text': 'description',
  'play.circle.fill': 'play_circle', bubble: 'chat_bubble',
  'photo.on.rectangle': 'photo_library', 'person.badge.plus': 'person_add', 'text.alignleft': 'notes',
  'pencil.circle': 'edit', pencil: 'edit', eye: 'visibility', eyes: 'visibility', person: 'person',
  laptopcomputer: 'laptop', clock: 'schedule', folder: 'folder', doc: 'description',
  photo: 'photo', trash: 'delete', ellipsis: 'more_vert',
};

export function SymbolView({ name, size, tintColor, style }: {
  name: string; size?: number; tintColor?: ColorValue; style?: StyleProp<ViewStyle>;
}) {
  return <Symbol name={{ android: icons[name] ?? 'info' }} size={size} tintColor={tintColor} style={style} />;
}
