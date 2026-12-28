import { File, Paths } from 'expo-file-system';
import { about, type Target } from '../lib/target';
import { machine } from './machine';
import { mayAsk, request } from './wire';

export function sourceOf(target: Target, key: string) {
  const m = machine.get();
  return (m && request(m, about('picture', target, { key }))) ?? { uri: '', headers: {} };
}

export async function copyOf(target: Target, key: string, name: string): Promise<File> {
  const { uri, headers } = sourceOf(target, key);
  const answer = await fetch(uri, { headers });
  if (answer.url && !mayAsk(answer.url)) throw new Error('It was sent on over plain HTTP, so it was left.');
  if (!answer.ok) throw new Error('The computer no longer has it.');
  const mime = answer.headers.get('content-type') ?? '';
  const ending = { 'image/jpeg': 'jpg', 'video/quicktime': 'mov', 'text/plain': 'txt' }[mime] ?? mime.split('/')[1] ?? 'bin';
  const plain = name.replace(/[^\p{L}\p{N} ._-]+/gu, ' ').trim().slice(0, 60) || 'file';
  const file = new File(Paths.cache, /\.\w{2,5}$/.test(plain) ? plain : `${plain}.${ending}`);
  if (file.exists) file.delete();
  file.write(new Uint8Array(await answer.arrayBuffer()));
  return file;
}
