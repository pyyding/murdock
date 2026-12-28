import { Children, createContext, Fragment, useContext, useState, type ReactNode } from 'react';
import { Pressable, RefreshControl, ScrollView as Scroll, Switch, Text as Words, View, type ColorValue, type ViewProps } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { Choice, open } from './dialogs.android';
import { SymbolView } from './icons.android';
import { c, mono, tones } from './theme';

export { SymbolView };
type Content = { children?: ReactNode };
type Modified = Content & { modifiers?: { $type: string; [key: string]: any }[] };
const properties = ({ modifiers = [] }: Modified) => Object.fromEntries(modifiers.map(m => [m.$type, m]));
const sizes: Record<string, number> = { caption: 12, footnote: 13, subheadline: 15, body: 16, headline: 17, title2: 22 };

export function Host({ children, style }: ViewProps & { matchContents?: object }) {
  return <View style={style}>{children}</View>;
}
export const RNHostView = ({ children }: Content & { matchContents?: boolean }) => children;
export const Spacer = ({ minLength }: { minLength?: number }) => <View style={{ flexGrow: 1, minWidth: minLength }} />;
export const VStack = ({ children, spacing }: Content & { spacing: number; alignment?: string }) =>
  <View style={{ flexShrink: 1, gap: spacing }}>{children}</View>;
export function HStack(props: Modified & { spacing?: number; alignment?: string }) {
  const label = properties(props).accessibilityLabel?.label;
  return <View accessible={!!label} accessibilityLabel={label} style={{ flexDirection: 'row', alignItems: 'center', flexShrink: 1, gap: props.spacing }}>{props.children}</View>;
}

export function Text(props: Modified) {
  const m = properties(props);
  const font = m.font;
  return (
    <Words numberOfLines={m.lineLimit?.limit} selectable={m.textSelection?.value}
      style={{ flexShrink: 1, color: m.foregroundStyle?.style.color ?? c.text, fontSize: font?.size ?? sizes[font?.textStyle],
        fontWeight: font?.weight === 'medium' ? '500' : font?.weight === 'semibold' ? '600' : font?.weight,
        fontFamily: font?.design === 'monospaced' ? mono : undefined, textAlign: m.frame ? 'center' : undefined }}>
      {props.children}
    </Words>
  );
}

export function Image(props: Modified & { systemName: string; size: number; color: ColorValue }) {
  const label = properties(props).accessibilityLabel?.label;
  return <View accessible={!!label} accessibilityLabel={label}><SymbolView name={props.systemName} size={props.size} tintColor={props.color} /></View>;
}

const LongPress = createContext<(() => void) | undefined>(undefined);
export function Button(props: Modified & { label?: string; systemImage?: string; role?: string; onPress: () => void }) {
  const m = properties(props);
  const hold = useContext(LongPress);
  const choosing = useContext(Choosing);
  if (choosing) return <Choice grave={props.role === 'destructive'} onPress={props.onPress}>{props.label}</Choice>;
  const filled = m.buttonStyle?.style === 'borderedProminent';
  const off = !!m.disabled?.disabled;
  return (
    <Pressable accessibilityRole="button" accessibilityLabel={m.accessibilityLabel?.label}
      accessibilityValue={m.accessibilityValue ? { text: m.accessibilityValue.value } : undefined}
      accessibilityState={{ selected: m.accessibilityAddTraits ? true : undefined, disabled: off }}
      disabled={off} android_ripple={{ color: c.line }} onLongPress={hold} onPress={props.onPress}
      style={{ minHeight: 48, justifyContent: 'center', paddingHorizontal: 8, paddingVertical: 10,
        borderRadius: filled ? 24 : 8, overflow: 'hidden', opacity: off ? 0.5 : m.opacity?.opacity,
        backgroundColor: filled ? m.tint?.tint.color : undefined }}>
      {props.label ? <Words style={{ color: props.role === 'destructive' ? tones.bad : c.link, fontSize: 16 }}>{props.label}</Words> : props.children}
    </Pressable>
  );
}

export const refreshable = (reload: () => Promise<void>) => ({ $type: 'refreshable', reload });
export function List(props: Modified) {
  const { left, right } = useSafeAreaInsets();
  const [busy, setBusy] = useState(false);
  const reload = properties(props).refreshable?.reload;
  const refresh = async () => {
    setBusy(true);
    try { await reload(); } finally { setBusy(false); }
  };
  return (
    <Scroll style={{ flex: 1, backgroundColor: c.grouped }} keyboardShouldPersistTaps="handled"
      contentContainerStyle={{ paddingLeft: left + 12, paddingRight: right + 12, paddingVertical: 16, gap: 16 }}
      refreshControl={reload ? <RefreshControl refreshing={busy} onRefresh={refresh} /> : undefined}>
      {props.children}
    </Scroll>
  );
}
// Android draws every row.
List.ForEach = function ForEach<Item>({ data, keyExtractor, children }: {
  data: readonly Item[]; keyExtractor: (item: Item, index: number) => string; estimatedItemSize?: number;
  children: (row: { item: Item; index: number }) => ReactNode;
}) {
  return data.map((item, index) => <Fragment key={keyExtractor(item, index)}>{children({ item, index })}</Fragment>);
};

export function Section({ title, header, children, footer }: Modified & { title?: string; header?: ReactNode; footer?: ReactNode }) {
  return <View style={{ gap: 6 }}>
    {header}
    {title ? <Words accessibilityRole="header" style={{ color: c.text2, fontWeight: '600', marginLeft: 12 }}>{title}</Words> : null}
    <View style={{ backgroundColor: c.card, padding: 8, gap: 4, borderRadius: 16 }}>{children}</View>
    {footer}
  </View>;
}

export const ScrollView = ({ children }: Modified & { axes: 'horizontal' }) => <Scroll horizontal>{children}</Scroll>;
export const SwipeActions = ({ children }: Content) => <View>{children}</View>;
SwipeActions.Actions = ({ children }: Content & { edge?: string; allowsFullSwipe?: boolean }) => <View style={{ alignSelf: 'flex-end' }}>{children}</View>;

const Choosing = createContext(false);
export function ContextMenu({ children }: Content) {
  const [trigger, items] = Children.toArray(children);
  return <LongPress.Provider value={() => open(<Choosing.Provider value>{items}</Choosing.Provider>)}>{trigger}</LongPress.Provider>;
}
ContextMenu.Trigger = ({ children }: Content) => children;
ContextMenu.Items = ({ children }: Content) => children;
export const Menu = ({ children, label }: Content & { label: string }) => <Choice onPress={() => open(<Choosing.Provider value>{children}</Choosing.Provider>)}>{label} ›</Choice>;

export function LabeledContent({ label, children }: Content & { label: string }) {
  return <HStack spacing={12}><Words style={{ color: c.text, fontSize: 16 }}>{label}</Words><Spacer />{children}</HStack>;
}
export function Toggle({ label, isOn, onIsOnChange }: { label: string; isOn: boolean; onIsOnChange: (on: boolean) => void }) {
  return <LabeledContent label={label}><Switch accessibilityLabel={label} value={isOn} onValueChange={onIsOnChange} /></LabeledContent>;
}
export function Stepper({ label, min, max, value, step, onValueChange }: {
  label: string; min: number; max: number; value: number; step: number; onValueChange: (n: number) => void;
}) {
  return <LabeledContent label={label}>{[-1, 1].map(n => (
    <Pressable key={n} accessibilityRole="button" accessibilityLabel={n < 0 ? 'Decrease' : 'Increase'}
      disabled={n < 0 ? value <= min : value >= max} android_ripple={{ color: c.fill }}
      style={{ padding: 14 }} onPress={() => onValueChange(value + n * step)}>
      <Words style={{ color: c.link, fontSize: 20 }}>{n < 0 ? '−' : '+'}</Words>
    </Pressable>
  ))}</LabeledContent>;
}

export function ContentUnavailableView({ title, description, actions }: { title: string; systemImage?: string; description: string; actions?: ReactNode }) {
  return <Scroll contentContainerStyle={{ flexGrow: 1, justifyContent: 'center', alignItems: 'center', padding: 24, gap: 12 }}>
    <Words style={{ color: c.text, fontSize: 20, textAlign: 'center' }}>{title}</Words>
    <Words style={{ color: c.text2, textAlign: 'center' }}>{description}</Words>
    {actions}
  </Scroll>;
}
