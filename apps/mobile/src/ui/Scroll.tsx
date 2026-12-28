import { ScrollView, useWindowDimensions, type ScrollViewInstance, type ScrollViewProps } from 'react-native';
import type { ReactNode, Ref } from 'react';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

export function Scroll({ side = 16, contentContainerStyle, ...rest }: ScrollViewProps & { side?: number; ref?: Ref<ScrollViewInstance> }) {
  const { left, right } = useSafeAreaInsets();
  return (
    <ScrollView
      contentInsetAdjustmentBehavior="automatic"
      {...rest}
      contentContainerStyle={[contentContainerStyle, { paddingLeft: left + side, paddingRight: right + side }]}
    />
  );
}

export const Across = ({ children }: { children: ReactNode }) => <ScrollView horizontal>{children}</ScrollView>;

export function Zoom({ children, style }: { children: ReactNode; style?: ScrollViewProps['style'] }) {
  const { width } = useWindowDimensions();
  return (
    <ScrollView
      key={width}
      maximumZoomScale={6}
      minimumZoomScale={1}
      centerContent
      contentInsetAdjustmentBehavior="automatic"
      showsHorizontalScrollIndicator={false}
      showsVerticalScrollIndicator={false}
      style={style}>
      {children}
    </ScrollView>
  );
}
