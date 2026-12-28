export type Contract = {
  asks: Record<string, string>;
  answers: Record<string, string>;
  sends: Record<string, string>;
  shapes: Record<string, string[] | Record<string, string | Record<string, string>>>;
  fallback: Record<string, unknown>;
  hides: string[];
};

export class Unreadable extends Error {
  constructor(where: string) {
    super(`The computer's answer cannot be read here (${where}). Update the older of the two.`);
    this.name = 'Unreadable';
  }
}

const HIDDEN = Symbol('hidden');

type Read = (v: any, where: string) => any;

export function reader(c: Contract): (path: string, answer: unknown) => unknown {
  const made = new Map<string, Read>();

  const field = (of: string): Read => {
    const known = made.get(of);
    if (known) return known;
    let built: Read | undefined;
    const selfReference: Read = (v, where) => built!(v, where);
    made.set(of, selfReference);
    built = make(of);
    made.set(of, built);
    return built;
  };

  const make = (of: string): Read => {
    const [, name, lists, marks] = /^(\w+)((?:\[\])*)([?~+]*)$/.exec(of)!;
    let r = one(name);
    for (let n = 0; n < lists.length; n += 2) {
      const each = r;
      r = (v, where) => {
        if (!Array.isArray(v)) throw new Unreadable(where);
        let hidden = false;
        for (let i = 0; i < v.length; i++) {
          v[i] = each(v[i], where);
          hidden ||= v[i] === HIDDEN;
        }
        return hidden ? v.filter((x) => x !== HIDDEN) : v;
      };
    }
    const sure = r;
    const orNull = marks.includes('?');
    const out = marks.includes('~');
    const later = marks.includes('+');
    return (v, where) => {
      if (v === undefined && out) return undefined;
      if (v === undefined && later) return orNull ? null : lists ? [] : empty(name);
      if (v === null && orNull) return null;
      const is = sure(v, where);
      return is !== HIDDEN ? is : orNull ? null : out ? undefined : HIDDEN;
    };
  };

  const plain = (type: string): Read => (v, where) => {
    if (typeof v !== type) throw new Unreadable(where);
    return v;
  };

  const object = (fields: Record<string, string>, called: string): Read => {
    const all = Object.entries(fields).map(([k, of]) => [k, field(of), `${called}.${k}`] as const);
    return (v, where) => {
      if (typeof v !== 'object' || v === null || Array.isArray(v)) throw new Unreadable(where);
      for (const [k, read, at] of all) {
        const is = read(v[k], at);
        if (is === HIDDEN) return HIDDEN;
        if (is !== undefined) v[k] = is;
        else delete v[k];
      }
      return v;
    };
  };

  const one = (name: string): Read => {
    if (name === 'string' || name === 'number' || name === 'boolean') return plain(name);
    const shape = c.shapes[name];
    const unknown = (where: string) => {
      if (Object.hasOwn(c.fallback, name)) return structured(c.fallback[name]);
      if (c.hides.includes(name)) return HIDDEN;
      throw new Unreadable(where);
    };
    if (Array.isArray(shape)) {
      const words = new Set(shape);
      return (v, where) => (words.has(plain('string')(v, where)) ? v : unknown(where));
    }
    if (Object.values(shape).some((x) => typeof x === 'object')) {
      const variants = new Map(
        Object.entries(shape as Record<string, Record<string, string>>).map(([tag, fields]) => [tag, object(fields, `${name}.${tag}`)]),
      );
      return (v, where) => {
        const tag = plain('string')(v?.type, where);
        const known = variants.get(tag);
        return known ? known(v, where) : unknown(where);
      };
    }
    return object(shape as Record<string, string>, name);
  };

  const empty = (name: string): unknown => {
    if (name === 'string') return '';
    if (name === 'number') return 0;
    if (name === 'boolean') return false;
    if (Object.hasOwn(c.fallback, name)) return structured(c.fallback[name]);
    const fields = Object.entries(c.shapes[name] as Record<string, string>);
    return Object.fromEntries(
      fields.filter(([, of]) => !of.includes('~')).map(([k, of]) => [k, of.includes('?') ? null : of.includes('[]') ? [] : empty(of.replace('+', ''))]),
    );
  };

  return (path, answer) => {
    const route = path.split('?')[0];
    const of = Object.hasOwn(c.answers, route) ? c.answers[route] : null;
    if (!of) return answer;
    const is = field(of)(answer, of);
    if (is === HIDDEN) throw new Unreadable(of);
    return is;
  };
}

const structured = (v: unknown) => (typeof v === 'object' ? { ...v } : v);
