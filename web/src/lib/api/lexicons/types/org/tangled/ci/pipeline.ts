import type {} from "@atcute/lexicons";
import * as v from "@atcute/lexicons/validations";
import * as OrgTangledCiTriggerManual from "./trigger/manual.js";
import * as OrgTangledCiTriggerSchedule from "./trigger/schedule.js";
import * as OrgTangledCiWorkflow from "./workflow.js";
import * as OrgTangledEventPullRequest from "../event/pullRequest.js";
import * as OrgTangledEventPush from "../event/push.js";

const _mainSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("org.tangled.ci.pipeline"),
  ),
  /**
   * Commit Id this pipeline is running on
   */
  commit: /*#__PURE__*/ v.string(),
  createdAt: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.datetimeString()),
  /**
   * Spindle-local pipeline id
   */
  id: /*#__PURE__*/ v.recordKeyString(),
  /**
   * Repository DID
   */
  repo: /*#__PURE__*/ v.didString(),
  /**
   * Repository DID that the commit was checked out from, if different from repo (e.g. a fork for a fork-based pull request)
   */
  sourceRepo: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.didString()),
  /**
   * Trigger event that triggered this pipeline.
   */
  get trigger() {
    return /*#__PURE__*/ v.variant([
      OrgTangledCiTriggerManual.mainSchema,
      OrgTangledCiTriggerSchedule.mainSchema,
      OrgTangledEventPullRequest.mainSchema,
      OrgTangledEventPush.mainSchema,
    ]);
  },
  /**
   * Triggered workflows
   * @minLength 1
   * @maxLength 50
   */
  get workflows() {
    return /*#__PURE__*/ v.constrain(/*#__PURE__*/ v.array(workflowSchema), [
      /*#__PURE__*/ v.arrayLength(1, 50),
    ]);
  },
});
const _workflowSchema = /*#__PURE__*/ v.object({
  $type: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.literal("org.tangled.ci.pipeline#workflow"),
  ),
  /**
   * Workflow definition where this workflow run is originated from.
   */
  get definition() {
    return OrgTangledCiWorkflow.mainSchema;
  },
  error: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.string()),
  finishedAt: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.datetimeString()),
  /**
   * Pipeline-local workflow id, usually same as name.
   * @minLength 1
   * @maxLength 128
   */
  id: /*#__PURE__*/ v.constrain(/*#__PURE__*/ v.string(), [
    /*#__PURE__*/ v.stringLength(1, 128),
  ]),
  /**
   * Human-readable name of the workflow
   * @maxLength 128
   */
  name: /*#__PURE__*/ v.optional(
    /*#__PURE__*/ v.constrain(/*#__PURE__*/ v.string(), [
      /*#__PURE__*/ v.stringLength(0, 128),
    ]),
  ),
  startedAt: /*#__PURE__*/ v.optional(/*#__PURE__*/ v.datetimeString()),
  /**
   * Workflow status
   */
  status: /*#__PURE__*/ v.literalEnum([
    "blocked",
    "cancelled",
    "failed",
    "pending",
    "running",
    "success",
    "timeout",
  ]),
});

type main$schematype = typeof _mainSchema;
type workflow$schematype = typeof _workflowSchema;

export interface mainSchema extends main$schematype {}
export interface workflowSchema extends workflow$schematype {}

export const mainSchema = _mainSchema as mainSchema;
export const workflowSchema = _workflowSchema as workflowSchema;

export interface Main extends v.InferInput<typeof mainSchema> {}
export interface Workflow extends v.InferInput<typeof workflowSchema> {}
