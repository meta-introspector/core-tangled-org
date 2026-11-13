<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, fn, userEvent, waitFor } from "storybook/test";
	import { encode } from "@atcute/cbor";
	import { pipelines } from "#fixtures/pipelines.ts";
	import type { PipelineSummary } from "#lib/components/repo/types.ts";
	import WorkflowRunView from "#lib/components/repo/pipelines/WorkflowRunView.svelte";

	const pipeline = pipelines[0];
	const workflow = pipeline.workflows[0];
	const failed = pipelines[1];

	const lintPipeline: PipelineSummary = {
		id: "3n27esgfgvj22",
		sha: "8cb7b4924e1d0a6f3b5c2e7d9a8f1b0c3d4e5f6a",
		createdAt: "2026-08-04T08:00:00Z",
		trigger: {
			kind: "pull_request",
			targetRef: "master",
			sourceLabel: "sl/knot-cob2",
			pullPath: "/tangled.org/core/pulls/4743"
		},
		workflows: [
			{
				name: "commit-lint.yml",
				status: "failed",
				duration: 25_000,
				error: "user step error: exited with code 1",
				startedAt: "2026-08-04T08:00:05Z",
				finishedAt: "2026-08-04T08:00:30Z"
			},
			{
				name: "fmt.yml",
				status: "success",
				duration: 24_000,
				startedAt: "2026-08-04T08:00:05Z",
				finishedAt: "2026-08-04T08:00:29Z"
			},
			{
				name: "test.yml",
				status: "success",
				duration: 108_000,
				startedAt: "2026-08-04T08:00:05Z",
				finishedAt: "2026-08-04T08:01:53Z"
			}
		]
	};

	const lintScript = `set -eu
lint=.tangled/hooks/commit-msg-lint.sh
chmod +x "$lint"

kind="\${TANGLED_PIPELINE_KIND:-push}"
head="\${TANGLED_COMMIT_SHA:-HEAD}"

# For a pull request, lint every commit between the target branch and the
# PR head. For a push, only the tip SHA is known, so lint just that.
if [ "$kind" = "pull_request" ]; then
  base_branch="\${TANGLED_PR_TARGET_BRANCH:-\${TANGLED_REPO_DEFAULT_BRANCH:-master}}"
  git fetch --depth=100 origin "$base_branch"
  base="$(git merge-base FETCH_HEAD "$head" || true)"
  if [ -n "$base" ]; then
    exec "$lint" --range "$base" "$head"
  fi
  echo "commit-lint: no merge-base with $base_branch; linting tip only" >&2
fi

exec "$lint" --rev "$head"`;

	const lintOutput = [
		"From https://knot1.tangled.sh/did:plc:j5hmlfdrwkvtxm7cjmu7j2is\n",
		" * branch              master     -> FETCH_HEAD\n",
		" * [new branch]        master     -> origin/master\n",
		"\u001b[32mok\u001b[0m     8cb7b492: nix: codegen\n",
		"\u001b[31mbad\u001b[0m    1d3f2a07: knot: clone by the renamed name from the registry, falling back to the repo DID when the manifest lags\n",
		"commit-lint: subject is longer than 72 characters\n"
	];

	const at = (seconds: number) => new Date(Date.UTC(2026, 7, 4, 8, 0, 5 + seconds)).toISOString();
	const run = "commit-lint.yml";

	const lintFrames: Array<["#control" | "#data", Record<string, unknown>]> = [
		[
			"#control",
			{
				time: at(0),
				workflow: run,
				step: -1,
				content: "microVM setup",
				kind: "system",
				status: "start"
			}
		],
		["#control", { time: at(6), workflow: run, step: -1, content: "", status: "end" }],
		[
			"#control",
			{
				time: at(6),
				workflow: run,
				step: 0,
				content: "Clone repository into workspace",
				kind: "system",
				command: "git init\ngit fetch --depth=1 origin 8cb7b492\ngit checkout FETCH_HEAD",
				status: "start"
			}
		],
		["#control", { time: at(8), workflow: run, step: 0, content: "", status: "end" }],
		[
			"#control",
			{
				time: at(8),
				workflow: run,
				step: 1,
				content: "NixOS config activation",
				kind: "system",
				status: "start"
			}
		],
		["#control", { time: at(24), workflow: run, step: 1, content: "", status: "end" }],
		[
			"#control",
			{
				time: at(24),
				workflow: run,
				step: 2,
				content: "lint commit messages",
				kind: "user",
				command: lintScript,
				status: "start"
			}
		],
		...lintOutput.map((content): ["#data", Record<string, unknown>] => [
			"#data",
			{ time: at(25), workflow: run, step: 2, content, stream: "stdout" }
		]),
		[
			"#control",
			{ time: at(26), workflow: run, step: 2, content: "", status: "end", outcome: "failed" }
		]
	];

	const frameBytes = ([t, body]: (typeof lintFrames)[number]) => {
		const header = encode({ op: 1, t });
		const payload = encode(body);
		const bytes = new Uint8Array(header.length + payload.length);
		bytes.set(header);
		bytes.set(payload, header.length);
		return bytes.buffer;
	};

	class ReplaySocket {
		binaryType = "arraybuffer";
		onmessage: ((event: { data: ArrayBuffer }) => void) | null = null;
		onclose: ((event: { wasClean: boolean }) => void) | null = null;
		onerror: (() => void) | null = null;
		constructor() {
			queueMicrotask(() => {
				for (const frame of lintFrames) this.onmessage?.({ data: frameBytes(frame) });
				this.onclose?.({ wasClean: true });
			});
		}
		close() {}
	}

	const replayLintLogs = () => {
		const original = window.WebSocket;
		window.WebSocket = ReplaySocket as unknown as typeof WebSocket;
		return () => {
			window.WebSocket = original;
		};
	};

	const { Story } = defineMeta({
		title: "Repo/Pipelines/WorkflowRunView",
		component: WorkflowRunView,
		args: {
			ownerHandle: "tangled.org",
			repoName: "core",
			spindle: "https://spindle.example.test",
			repoDid: "did:plc:repo",
			pipeline,
			workflow
		}
	});
</script>

<Story
	name="Skeleton fixture"
	args={{ pipeline: lintPipeline, workflow: lintPipeline.workflows[0] }}
	beforeEach={replayLintLogs}
/>

<Story
	name="Retry a finished run"
	args={{ pipeline: failed, workflow: failed.workflows[1], retry: fn(async () => "3mretried") }}
	play={async ({ canvas, args }) => {
		await userEvent.click(await canvas.findByTestId("retryPipeline"));
		await waitFor(() => expect(args.retry).toHaveBeenCalledOnce());
	}}
/>

<Story
	name="No retry while running"
	args={{ retry: fn(async () => "3mretried") }}
	play={async ({ canvas }) => {
		await canvas.findByText(workflow.name, { selector: "[title]" });
		await expect(canvas.queryByTestId("retryPipeline")).toBeNull();
	}}
/>
