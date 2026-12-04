import { ok } from "@atcute/client";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { spindleXrpc, type SpindleTarget } from "#lib/api/spindlewrite.ts";
import type { Did } from "#lib/api/syntax.ts";
import { mainSchema as approvePipelineSchema } from "#lib/api/lexicons/types/org/tangled/ci/approvePipeline.ts";
import { mainSchema as declareRepoSchema } from "#lib/api/lexicons/types/org/tangled/ci/declareRepo.ts";
import { mainSchema as retryPipelineSchema } from "#lib/api/lexicons/types/org/tangled/ci/retryPipeline.ts";
import { mainSchema as notifyEventSchema } from "#lib/api/lexicons/types/org/tangled/event/notifyEvent.ts";

export const approvePipeline = async (
	agent: OAuthUserAgent,
	spindle: URL,
	target: SpindleTarget,
	pipeline: string
): Promise<void> => {
	await ok(
		(await spindleXrpc(agent, spindle, target)).call(approvePipelineSchema, {
			input: { repo: target.repoDid, pipeline }
		})
	);
};

export const retryPipeline = async (
	agent: OAuthUserAgent,
	spindle: URL,
	target: SpindleTarget,
	pipeline: string,
	workflows?: string[]
): Promise<string> => {
	const retried = await ok(
		(await spindleXrpc(agent, spindle, target)).call(retryPipelineSchema, {
			input: { repo: target.repoDid, pipeline, workflows }
		})
	);
	return retried.pipeline;
};

export interface ManualRun {
	commit: string;
	ref: string;
	workflows: string[];
	inputs: { key: string; value: string }[];
}

export const triggerManualPipeline = async (
	agent: OAuthUserAgent,
	spindle: URL,
	target: SpindleTarget,
	run: ManualRun
): Promise<string> => {
	const out = await ok(
		(await spindleXrpc(agent, spindle, target)).call(notifyEventSchema, {
			input: {
				repo: target.repoDid,
				event: {
					$type: "org.tangled.ci.trigger.manual",
					repo: target.repoDid,
					commit: run.commit,
					ref: run.ref,
					workflows: run.workflows,
					inputs: run.inputs
				}
			}
		})
	);
	const pipeline = out.ci?.pipelines?.[0];
	if (!pipeline) throw new Error("The spindle accepted the run but returned no pipeline");
	return pipeline;
};

// no knot on purpose, a knot switches the call to a repo token
export const declareRepo = async (
	agent: OAuthUserAgent,
	spindle: URL,
	repoDid: Did
): Promise<void> => {
	await ok(
		(await spindleXrpc(agent, spindle, { repoDid })).call(declareRepoSchema, {
			input: { repo: repoDid }
		})
	);
};
