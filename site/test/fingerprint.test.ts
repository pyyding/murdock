import { expect, it } from 'vitest';
import { fingerprint } from '../worker/fingerprint';

const TRACE = `   0: std::panicking::begin_panic_handler
   1: core::option::unwrap_failed
   2: <alloc::boxed::Box<F,A> as core::ops::function::FnOnce<Args>>::call_once
   3: murdock::list::row::h0123456789abcdef
             at ./src/list.rs:42:9
   4: <murdock::list::List as gpui::Render>::render
   5: gpui::window::draw
   6: gpui::app::run`;

it('is the same for one crash, whatever differs between two runs', async () => {
  const one = await fingerprint('no entry for "a/b.rs" at /home/ann/x.rs:10, 0xdeadbeef', TRACE);
  const other = await fingerprint(
    'no entry for "c.rs" at /Users/bo/work/x.rs:200, 0x1234\nmore words',
    TRACE.replace('h0123456789abcdef', 'hfedcba9876543210').replace(':42:9', ':57:1').replace('3: ', '3: 0x55d0aa - ').replace('gpui::app::run', 'something::deeper'),
  );
  expect(other).toBe(one);
});

it('differs when the words or the functions do', async () => {
  const one = await fingerprint('it broke', TRACE);
  expect(await fingerprint('it broke otherwise', TRACE)).not.toBe(one);
  expect(await fingerprint('it broke', TRACE.replace('murdock::list::row', 'murdock::diff::row'))).not.toBe(one);
});

it('goes by the words when a backtrace has no names', async () => {
  const one = await fingerprint('it broke', '   0: <unknown>\n   1: 0x55d0aa');
  expect(await fingerprint('it broke', '   0: <unknown>\n   1: 0x66e1bb')).toBe(one);
  expect(await fingerprint('it broke', '')).toBe(one);
});
