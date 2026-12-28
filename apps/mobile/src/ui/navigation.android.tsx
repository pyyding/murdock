import { Stack as Router } from 'expo-router';
import { Children, isValidElement, type ReactNode } from 'react';
import { Pressable, Text, View, type ColorValue } from 'react-native';
import { Choice, open } from './dialogs.android';
import { SymbolView } from './icons.android';
import { c } from './theme';

export { useLocalSearchParams, useRouter } from 'expo-router';
type Content = { children?: ReactNode };
type Item = Content & {
  icon?: string; accessibilityLabel?: string; disabled?: boolean; onPress: () => void;
  variant?: string; tintColor?: ColorValue; destructive?: boolean; isOn?: boolean;
};

// Expo's Android toolbar requires an image even for a text-only action.
function Button({ children, icon, accessibilityLabel, disabled, onPress, variant, tintColor }: Omit<Item, 'onPress'> & { onPress?: () => void }) {
  const filled = variant === 'prominent';
  const color = filled ? (tintColor === c.ink ? c.onInk : c.onGo) : c.ink;
  return (
    <Pressable accessibilityRole="button" accessibilityLabel={accessibilityLabel} disabled={disabled}
      android_ripple={{ color: c.line }} onPress={onPress}
      style={{ minWidth: 48, minHeight: 48, paddingHorizontal: 10, alignItems: 'center', justifyContent: 'center',
        borderRadius: 24, overflow: 'hidden', opacity: disabled ? 0.45 : 1, backgroundColor: filled ? tintColor : undefined }}>
      {icon ? <SymbolView name={icon} size={24} tintColor={color} /> : <Text style={{ color, fontWeight: '600' }}>{children}</Text>}
    </Pressable>
  );
}

function Toolbar({ children, placement }: Content & { placement?: 'left' | 'right' }) {
  const row = <View style={{ flexDirection: 'row', flexWrap: 'wrap', alignItems: 'center', backgroundColor: c.page }}>{children}</View>;
  if (!placement) return row;
  return <Router.Screen options={placement === 'left' ? { headerLeft: () => row } : { headerRight: () => row }} />;
}

function Label({ children }: Content) {
  return <Text numberOfLines={1} style={{ maxWidth: 180, color: c.text }}>{children} ▾</Text>;
}

function Menu({ children, inline, title, icon, accessibilityLabel }: Content & {
  inline?: boolean; title?: string; icon?: string; accessibilityLabel?: string;
}) {
  if (inline) return <>{title ? <Text style={{ margin: 16, color: c.text2 }}>{title}</Text> : null}{children}</>;
  const items = Children.toArray(children);
  const label = (item: ReactNode) => isValidElement(item) && item.type === Label;
  const show = () => open(items.filter(item => !label(item)));
  if (title) return <Choice onPress={show}>{title} ›</Choice>;
  return <Button accessibilityLabel={accessibilityLabel ?? 'More'} icon={icon} onPress={show}>{items.find(label)}</Button>;
}

Toolbar.Menu = Menu;
Toolbar.Label = Label;
Toolbar.MenuAction = ({ children, onPress, destructive, isOn }: Item) =>
  <Choice grave={destructive} selected={isOn} onPress={onPress}>{children}</Choice>;
Toolbar.Button = Button;
Toolbar.Spacer = () => <View style={{ flexGrow: 1 }} />;

export const Stack = { Screen: Router.Screen, SearchBar: Router.SearchBar, Toolbar };
