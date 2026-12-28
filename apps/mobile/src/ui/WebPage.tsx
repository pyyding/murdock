import { WebView } from 'react-native-webview';
import { drawsDark, staysIn } from '@/lib/page';
import { c } from './theme';

const nowhere = () => {};

// A page somebody else wrote (docs/artifacts.md, "On the phone"). The computer put the policy in `html`; this holds
// what no policy does: no script runs, it goes nowhere, and it has no address, cookies or storage of ours.
export function WebPage({ html, title, onStopped }: { html: string; title: string; onStopped: () => void }) {
  return (
    <WebView
      style={{ backgroundColor: drawsDark(html) ? c.page : c.behindPage }}
      source={{ html }}
      accessibilityLabel={title}
      javaScriptEnabled={false}
      // All of them, as the web view opens one it is not told of in another app before it asks.
      originWhitelist={['*']}
      onShouldStartLoadWithRequest={({ url }) => staysIn(url)}
      onOpenWindow={nowhere}
      onContentProcessDidTerminate={onStopped}
      incognito
      cacheEnabled={false}
      useSharedProcessPool={false}
      contentInsetAdjustmentBehavior="automatic"
      allowsLinkPreview={false}
      dataDetectorTypes="none"
      mediaCapturePermissionGrantType="deny"
    />
  );
}
