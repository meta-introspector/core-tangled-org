<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, fn, screen, userEvent, waitFor } from "storybook/test";
	import { installFetch } from "#storybook/installFetch.ts";
	import { hang, serviceAuth } from "#storybook/respond.ts";
	import type { BranchSummary } from "#lib/api/repo.ts";
	import type * as CiDefs from "#lib/api/lexicons/types/org/tangled/ci/defs.ts";
	import RunWorkflowDialog from "#lib/components/repo/pipelines/RunWorkflowDialog.svelte";

	const repoDid = "did:plc:repo";
	const spindle = "spindle.example.test";
	const head = "9f2c1ab4d8e7350f6b1c2d9e4a5b6c7d8e9f0a1b";
	const pipelineId = "01K1XJ4WPQ0000000000000009";

	const branches: BranchSummary[] = [
		{
			name: "master",
			hash: head,
			when: "2026-08-04T09:00:00Z",
			isDefault: true,
			message: "spindle: retry failed log uploads\n\nSigned-off-by: alice <alice@tangled.org>"
		},
		{
			name: "fix-packfile-timeout",
			hash: "3d7e91c05fa2b8461d0e5c7a9b3f2e1d4c6a8b0f",
			when: "2026-08-03T16:20:00Z",
			isDefault: false,
			message: "knotserver: raise the packfile timeout"
		},
		{
			name: "release/1.14",
			hash: "b81f03d2c6e94a7751d0c3e8f2a4b6c8d0e1f3a5",
			when: "2026-07-21T11:05:00Z",
			isDefault: false
		}
	];

	const workflow = (id: string, triggers: CiDefs.Workflow["triggers"]): CiDefs.Workflow => ({
		id,
		source: {
			$type: "org.tangled.ci.defs#fileSource",
			repo: repoDid,
			commit: head,
			path: `.tangled/workflows/${id}`
		},
		triggers
	});

	const push = "org.tangled.event.push";
	const pullRequest = "org.tangled.event.pullRequest";
	const manual = "org.tangled.ci.trigger.manual";

	const workflows = [
		workflow("build.yml", [push, pullRequest, manual]),
		workflow("deploy.yml", [manual]),
		workflow("lint.yml", [push, pullRequest])
	];

	const xrpcError = (status: number, error: string, message: string) =>
		Response.json({ error, message }, { status });

	const started = () => Response.json({ ci: { pipelines: [pipelineId] } });

	const notified = fn();

	interface Spindle {
		definitions?: () => Response | Promise<Response>;
		run?: () => Response | Promise<Response>;
	}

	const spindleAnswers =
		({ definitions = () => Response.json({ workflows }), run = started }: Spindle = {}) =>
		() =>
			installFetch((url, init) => {
				if (url.host !== spindle) return undefined;
				if (url.pathname.endsWith("org.tangled.ci.listWorkflowDefinitions"))
					return definitions();
				if (url.pathname.endsWith("org.tangled.event.notifyEvent")) {
					notified(JSON.parse(String(init?.body)));
					return run();
				}
				return new Response(null, { status: 404 });
			});

	const runButton = () => screen.getByRole("button", { name: /^run (\d+ workflows|workflow)$/i });

	const settled = () =>
		waitFor(() =>
			expect(screen.getByText("2 of 2 manual workflows selected")).toBeInTheDocument()
		);

	const addInput = async (name: string, value: string) => {
		await userEvent.click(screen.getByRole("button", { name: /add input/i }));
		const names = screen.getAllByLabelText("Input name");
		const values = screen.getAllByPlaceholderText("value");
		await waitFor(() => expect(names[names.length - 1]).toHaveFocus());
		if (name) await userEvent.type(names[names.length - 1], name);
		if (value) await userEvent.type(values[values.length - 1], value);
	};

	const submit = async () => {
		await settled();
		await userEvent.click(runButton());
	};

	const { Story } = defineMeta({
		title: "Repo/Pipelines/RunWorkflowDialog",
		component: RunWorkflowDialog,
		tags: ["autodocs"],
		parameters: { auth: { respond: serviceAuth } },
		args: {
			open: true,
			ownerHandle: "tangled.org",
			repoName: "core",
			repo: { repoDid, private: false },
			spindle,
			loadBranches: () => Promise.resolve(branches)
		}
	});
</script>

<Story
	name="Default"
	beforeEach={spindleAnswers()}
	play={async () => {
		await settled();
		await expect(runButton()).toHaveTextContent("Run 2 workflows");
		await expect(runButton()).toBeEnabled();
	}}
/>

<Story
	name="Loading branches"
	args={{ loadBranches: () => new Promise<BranchSummary[]>(() => {}) }}
	beforeEach={spindleAnswers()}
/>

<Story
	name="Branches failed"
	args={{ loadBranches: () => Promise.reject(new Error("knot unreachable")) }}
	beforeEach={spindleAnswers()}
	play={async () => {
		await waitFor(() =>
			expect(screen.getByRole("alert")).toHaveTextContent(
				"Couldn't list this repository's branches"
			)
		);
		await expect(runButton()).toBeDisabled();
	}}
/>

<Story
	name="Loading workflows"
	beforeEach={spindleAnswers({ definitions: hang })}
	play={async () => {
		await waitFor(() => expect(screen.getByLabelText(/^workflows/i)).toBeDisabled());
		await expect(runButton()).toBeDisabled();
	}}
/>

<Story
	name="Single workflow"
	beforeEach={spindleAnswers({
		definitions: () => Response.json({ workflows: [workflows[1], workflows[2]] })
	})}
	play={async () => {
		await waitFor(() =>
			expect(screen.getByText("1 of 1 manual workflows selected")).toBeInTheDocument()
		);
		await expect(runButton()).toHaveTextContent("Run workflow");
	}}
/>

<Story
	name="No manual workflows"
	beforeEach={spindleAnswers({
		definitions: () => Response.json({ workflows: [workflows[2]] })
	})}
	play={async () => {
		await waitFor(() =>
			expect(screen.getByText(/can be triggered\s+manually/i)).toBeInTheDocument()
		);
		await expect(runButton()).toBeDisabled();
	}}
/>

<Story
	name="Invalid workflow file"
	beforeEach={spindleAnswers({
		definitions: () =>
			xrpcError(
				500,
				"Generic",
				"loading pipeline: parsing workflow build.yml: yaml: line 2: did not find expected key"
			)
	})}
	play={async () => {
		await waitFor(() =>
			expect(screen.getByRole("alert")).toHaveTextContent(
				"build.yml on master isn't a valid workflow"
			)
		);
		await expect(screen.getByRole("button", { name: /retry/i })).toBeEnabled();
	}}
/>

<Story
	name="Branch gone"
	beforeEach={spindleAnswers({
		definitions: () => xrpcError(400, "RefNotFound", "ref not found")
	})}
	play={async () => {
		await waitFor(() =>
			expect(screen.getByRole("alert")).toHaveTextContent("master no longer exists")
		);
	}}
/>

<Story
	name="Spindle busy"
	beforeEach={spindleAnswers({
		definitions: () => xrpcError(429, "RateLimitExceeded", "too many requests")
	})}
	play={async () => {
		await waitFor(() =>
			expect(screen.getByRole("alert")).toHaveTextContent(/busy reading workflows/i)
		);
	}}
/>

<Story
	name="With inputs"
	beforeEach={spindleAnswers()}
	play={async () => {
		await settled();
		await addInput("environment", "staging");
		await addInput("dry_run", "true");
		await expect(screen.getByText("TANGLED_INPUT_ENVIRONMENT")).toBeVisible();
		await expect(screen.getByText("TANGLED_INPUT_DRY_RUN")).toBeVisible();
	}}
/>

<Story
	name="Invalid inputs"
	beforeEach={spindleAnswers()}
	play={async () => {
		await settled();
		await addInput("deploy-target", "staging");
		await addInput("region", "eu");
		await addInput("REGION", "us");
		await addInput("", "orphan");
		await userEvent.click(runButton());
		await expect(
			screen.getByText("Use letters, digits and underscores, like deploy_target")
		).toBeVisible();
		await expect(screen.getByText("Same name as another input")).toBeVisible();
		await expect(screen.getByText("Add a name for this value")).toBeVisible();
		await expect(screen.getAllByLabelText("Input name")[0]).toHaveFocus();
	}}
/>

<Story
	name="Nothing selected"
	beforeEach={spindleAnswers()}
	play={async () => {
		await settled();
		await userEvent.click(screen.getByLabelText(/^workflows/i));
		await userEvent.click(await screen.findByRole("option", { name: /build\.yml/ }));
		await userEvent.click(screen.getByRole("option", { name: /deploy\.yml/ }));
		await waitFor(() =>
			expect(screen.getByText("Choose at least one workflow")).toBeInTheDocument()
		);
	}}
/>

<Story
	name="Starting"
	beforeEach={spindleAnswers({ run: hang })}
	play={async () => {
		await submit();
		await waitFor(() => expect(screen.getByRole("button", { name: /cancel/i })).toBeDisabled());
	}}
/>

<Story
	name="Started"
	beforeEach={spindleAnswers()}
	play={async () => {
		notified.mockClear();
		await settled();
		await addInput("environment", "staging");
		await userEvent.click(runButton());
		await waitFor(() => expect(notified).toHaveBeenCalledOnce());
		await expect(notified.mock.calls[0][0]).toEqual({
			repo: repoDid,
			event: {
				$type: "org.tangled.ci.trigger.manual",
				repo: repoDid,
				commit: head,
				ref: "refs/heads/master",
				workflows: ["build.yml", "deploy.yml"],
				inputs: [{ key: "environment", value: "staging" }]
			}
		});
	}}
/>

<Story
	name="Signed out"
	parameters={{ auth: false }}
	beforeEach={spindleAnswers()}
	play={async () => {
		await submit();
		await waitFor(() =>
			expect(screen.getByRole("alert")).toHaveTextContent("Sign in to run workflows")
		);
	}}
/>

<Story
	name="No push access"
	beforeEach={spindleAnswers({
		run: () => xrpcError(403, "AccessControl", "not a collaborator")
	})}
	play={async () => {
		await submit();
		await waitFor(() =>
			expect(screen.getByRole("alert")).toHaveTextContent(
				"You need push access to run workflows here"
			)
		);
		await expect(runButton()).toBeEnabled();
	}}
/>

<Story
	name="Owner paused"
	beforeEach={spindleAnswers({
		run: () => xrpcError(403, "OwnerPaused", "pipelines paused")
	})}
	play={async () => {
		await submit();
		await waitFor(() =>
			expect(screen.getByRole("alert")).toHaveTextContent(/pipelines are paused/i)
		);
	}}
/>

<Story
	name="Branch moved"
	beforeEach={spindleAnswers({
		run: () =>
			xrpcError(
				500,
				"Generic",
				`failed to trigger pipeline: ref refs/heads/master does not contain commit ${head}`
			)
	})}
	play={async () => {
		await submit();
		await waitFor(() =>
			expect(screen.getByRole("alert")).toHaveTextContent("master moved while this was open")
		);
		await expect(screen.getByRole("button", { name: /retry/i })).toBeEnabled();
	}}
/>

<Story
	name="Run refused"
	beforeEach={spindleAnswers({
		run: () => xrpcError(400, "InvalidRequest", "input DEPLOY_TARGET exceeds 4096 bytes")
	})}
	play={async () => {
		await submit();
		await waitFor(() =>
			expect(screen.getByRole("alert")).toHaveTextContent("The spindle refused this run")
		);
		await userEvent.click(screen.getByRole("button", { name: /show code/i }));
		await waitFor(() =>
			expect(screen.getByText("input DEPLOY_TARGET exceeds 4096 bytes")).toBeVisible()
		);
	}}
/>
