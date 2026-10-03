import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";
import * as OrgTangledLabelDefs from "../label/defs.js";
import * as OrgTangledMarkupMarkdown from "../markup/markdown.js";
import * as ShTangledActorDefs from "../../../sh/tangled/actor/defs.js";
import * as ShTangledRepoDefs from "../../../sh/tangled/repo/defs.js";

const _ticketStateSchema = /*#__PURE__*/ v.literalEnum([
  "closed",
  "completed",
  "open",
]);
const _ticketViewDetailedSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("org.tangled.track.defs#ticketViewDetailed"),
  ),
  /**
   * Last editor of the ticket record (`x-tngl-editor`).
   */
  get author() {
    return ShTangledActorDefs.profileViewBasicSchema;
  },
  get body() {
    return /*#__PURE__*/ v.optional(
      /*#__PURE__*/ v.variant([OrgTangledMarkupMarkdown.mainSchema]),
    );
  },
  cid: /*#__PURE__*/ v.cidString(),
  createdAt: /*#__PURE__*/ v.datetimeString(),
  get repo() {
    return ShTangledRepoDefs.repoViewBasicSchema;
  },
  get state() {
    return ticketStateSchema;
  },
  get tangledLabels() {
    return /*#__PURE__*/ v.optional(
      /*#__PURE__*/ v.array(
        /*#__PURE__*/ v.variant([OrgTangledLabelDefs.labelTokenSchema]),
      ),
    );
  },
  /**
   * Present when the ticket is a pull request.
   */
  targetBranch: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.string()),
  get title() {
    return /*#__PURE__*/ v.variant([OrgTangledMarkupMarkdown.inlineSchema]);
  },
  uri: /*#__PURE__*/ v.resourceUriString(),
});

type ticketState$schematype = typeof _ticketStateSchema;
type ticketViewDetailed$schematype = typeof _ticketViewDetailedSchema;

export interface ticketStateSchema extends ticketState$schematype {}
export interface ticketViewDetailedSchema extends ticketViewDetailed$schematype {}

export const ticketStateSchema = _ticketStateSchema as ticketStateSchema;
export const ticketViewDetailedSchema =
  _ticketViewDetailedSchema as ticketViewDetailedSchema;

export type TicketState = v.InferInput<typeof ticketStateSchema>;
export interface TicketViewDetailed extends v.InferInput<
  typeof ticketViewDetailedSchema
> {}
