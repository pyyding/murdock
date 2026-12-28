import { Stack, useRouter } from '@/ui/navigation';

export function CloseButton({ onPress }: { onPress?: () => void }) {
  const router = useRouter();
  return (
    <Stack.Toolbar placement="left">
      <Stack.Toolbar.Button icon="xmark" accessibilityLabel="Close" onPress={onPress ?? (() => router.back())} />
    </Stack.Toolbar>
  );
}
