import { useWindowDimensions } from 'react-native';

export const useLargeText = () => useWindowDimensions().fontScale > 1.6;
