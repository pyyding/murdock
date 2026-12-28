import { NativeTabs } from 'expo-router/native-tabs';
import { useEffect } from 'react';
import { useHome } from '@/api/home';
import { readAhead } from '@/api/read';
import { about } from '@/lib/target';
import { c } from '@/ui/theme';

const AHEAD = 5;

export default function Tabs() {
  const { data, at } = useHome();
  const waiting = data?.review.filter((r) => r.waiting).length ?? 0;
  useEffect(() => {
    if (!data) return;
    const merges = data.mine.filter((r) => r.pr && r.op?.op === 'merge');
    readAhead([...data.review.filter((r) => r.waiting), ...merges].slice(0, AHEAD).map((r) => ({ path: about('change', { repo: r.repo, pr: String(r.pr) }), changed: r.updated })));
  }, [data, at]);
  return (
    <NativeTabs tintColor={c.ink} badgeBackgroundColor={c.badge} minimizeBehavior="onScrollDown">
      <NativeTabs.Trigger name="(review)">
        <NativeTabs.Trigger.Icon sf={{ default: 'eyes', selected: 'eyes' }} md="rate_review" />
        <NativeTabs.Trigger.Label>Review</NativeTabs.Trigger.Label>
        {waiting ? <NativeTabs.Trigger.Badge>{String(waiting)}</NativeTabs.Trigger.Badge> : null}
      </NativeTabs.Trigger>
      <NativeTabs.Trigger name="mine">
        <NativeTabs.Trigger.Icon sf={{ default: 'person', selected: 'person.fill' }} md="person" />
        <NativeTabs.Trigger.Label>Mine</NativeTabs.Trigger.Label>
      </NativeTabs.Trigger>
      <NativeTabs.Trigger name="search" role="search">
        <NativeTabs.Trigger.Icon sf="magnifyingglass" md="search" />
        <NativeTabs.Trigger.Label>Search</NativeTabs.Trigger.Label>
      </NativeTabs.Trigger>
    </NativeTabs>
  );
}
