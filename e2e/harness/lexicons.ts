// types only, so a run never loads anything from web/
import type {} from "../../web/src/lib/api/lexicons/index";
import type { Records } from "@atcute/lexicons/ambient";

export type RecordNsid = keyof Records;

export type { Main as Profile } from "../../web/src/lib/api/lexicons/types/org/tangled/actor/profile";
export type { Main as Comment } from "../../web/src/lib/api/lexicons/types/org/tangled/feed/comment";
export type { Main as Follow } from "../../web/src/lib/api/lexicons/types/org/tangled/graph/follow";
export type { Main as PublicKey } from "../../web/src/lib/api/lexicons/types/org/tangled/key/sshKey";
export type { Main as LabelDefinition } from "../../web/src/lib/api/lexicons/types/org/tangled/label/definition";
export type { Main as Declaration } from "../../web/src/lib/api/lexicons/types/org/tangled/repo/declaration";
export type { Main as Patch } from "../../web/src/lib/api/lexicons/types/org/tangled/review/patch";
export type { Main as KnotArtifact } from "../../web/src/lib/api/lexicons/types/org/tangled/repo/artifact";
export type { Main as Ticket } from "../../web/src/lib/api/lexicons/types/org/tangled/track/ticket";
export type { Main as LegacyRepo } from "../../web/src/lib/api/lexicons/types/sh/tangled/repo";
export type { Main as Artifact } from "../../web/src/lib/api/lexicons/types/sh/tangled/repo/artifact";
export type { $input as PocketPreferences } from "../../web/src/lib/api/lexicons/types/com/bad-example/pocket/putPreferences";
