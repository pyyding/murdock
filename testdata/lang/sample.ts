import { Injectable } from '@angular/core';
import type { Book } from './book';

export const ROUTES: Routes = [];
export type Filter = 'all' | 'open';
export enum Level { Low = 1, High }

export interface Loader {
  load(id: number): Promise<Book[]>;
  name?: string;
}

@Injectable({ providedIn: 'root' })
export class BookService implements Loader {
  private cache = new Map<number, Book[]>();
  readonly limit = 10;

  constructor(private http: HttpClient) {}

  async load(id: number): Promise<Book[]> {
    const found = this.cache.get(id) ?? [];
    return found.filter((a) => slugify(a.label) === `x${id}`);
  }
}

export abstract class Base {
  abstract run(): void;
}

namespace Inner { export const y = 2; }

function slugify(s: string): string { return s.toLowerCase(); }
const handler = async () => { /* noop */ };
