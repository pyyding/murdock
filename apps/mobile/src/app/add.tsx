import { useRouter } from '@/ui/navigation';
import { CloseButton } from '@/ui/CloseButton';
import { Pairing } from '@/ui/Pairing';

export default function Add() {
  const router = useRouter();
  return (
    <>
      <CloseButton />
      <Pairing done={() => router.dismissAll()} />
    </>
  );
}
