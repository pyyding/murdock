import type { ComponentType } from 'react';
import { useLocalSearchParams } from '@/ui/navigation';

export function apart(Page: ComponentType) {
  return function Apart() {
    return <Page key={JSON.stringify(useLocalSearchParams())} />;
  };
}
