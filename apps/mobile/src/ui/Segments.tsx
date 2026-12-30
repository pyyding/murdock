import { Host, Picker, Text } from '@expo/ui/swift-ui';
import { disabled, pickerStyle, tag } from '@expo/ui/swift-ui/modifiers';
import { StyleSheet } from 'react-native';
import { useLargeText } from '@/lib/large';
import { Choices } from './Choices';

export type SegmentsProps = { of: { id: string; says: string }[]; on: string | null; off?: boolean; pick: (id: string) => void };

/** A longer word is cut where two stand side by side. */
const FITS = 22;

export function Segments(all: SegmentsProps) {
  const { of, on, off, pick } = all;
  if (useLargeText() || of.length > 3 || of.some((x) => x.says.length > FITS)) return <Choices {...all} />;
  return (
    <Host matchContents={{ vertical: true }} style={styles.wide}>
      <Picker selection={on ?? ''} onSelectionChange={(id: string) => id !== on && pick(id)} modifiers={[pickerStyle('segmented'), disabled(!!off)]}>
        {of.map((x) => <Text key={x.id} modifiers={[tag(x.id)]}>{x.says}</Text>)}
      </Picker>
    </Host>
  );
}

const styles = StyleSheet.create({ wide: { width: '100%' } });
