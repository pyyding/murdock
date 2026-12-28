import React, { useState } from 'react';

type Props = { title: string; count?: number };

export interface Row { id: number }

export function Counter({ title, count = 0 }: Props) {
  const [n, setN] = useState<number>(count);
  return (
    <div className="counter" onClick={() => setN(n + 1)}>
      <h1>{title}</h1>
      <span>{n > 3 ? 'many' : n}</span>
    </div>
  );
}

export const List = ({ rows }: { rows: Row[] }) => <ul>{rows.map((r) => <li key={r.id}>{r.id}</li>)}</ul>;

class Legacy extends React.Component<Props> {
  render() { return null; }
}
