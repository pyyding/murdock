import { redirect } from 'react-router';
import type { Route } from './+types/sample';

export async function clientLoader({ params }: Route.ClientLoaderArgs) {
  return { id: params.id };
}

export async function clientAction({ request }: Route.ClientActionArgs) {
  const data = await request.formData();
  return redirect(`/x/${data.get('id')}`);
}

export const loader = async () => ({ ok: true });

export function shouldRevalidate() {
  return false;
}

// not a door: a hook exported beside the route
export const useSampleFetcher = () => null;

const Component = ({ loaderData }: Route.ComponentProps) => <div>{loaderData.id}</div>;

export default Component;
