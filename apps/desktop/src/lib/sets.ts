import type { CopierSettings, CopySet } from '../api/types';
import { accountText } from './accounts';

export type Role = 'master' | 'follower' | 'unused';

/** The set an account belongs to (as master or follower). */
export function setOf(settings: CopierSettings | null | undefined, login: number | null | undefined): CopySet | undefined {
  if (!settings || login == null) return undefined;
  return settings.sets.find((s) => s.master === login || s.followers.some((f) => f.login === login));
}

export function roleOf(settings: CopierSettings | null | undefined, login: number | null | undefined): Role {
  const set = setOf(settings, login);
  return !set ? 'unused' : set.master === login ? 'master' : 'follower';
}

/** A set's label: its name, or its master. */
export function setLabel(settings: CopierSettings | null | undefined, set: CopySet): string {
  return set.name?.trim() || accountText(settings, set.master);
}
