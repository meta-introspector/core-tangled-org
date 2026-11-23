import { describe, expect, it } from "vitest";
import { ClientResponseError } from "@atcute/client";
import type * as CiDefs from "#lib/api/lexicons/types/org/tangled/ci/defs.ts";
import {
	commitOf,
	definitionsError,
	envName,
	inputError,
	isManual,
	runError,
	triggerInputs,
	type CustomInput
} from "#lib/components/repo/pipelines/runWorkflow.ts";

const SHA = "a".repeat(40);
const MANUAL = "org.tangled.ci.trigger.manual";

const workflow = (id: string, triggers: string[]): CiDefs.Workflow => ({
	id,
	triggers,
	source: {
		$type: "org.tangled.ci.defs#fileSource",
		repo: "did:plc:repo",
		commit: SHA,
		path: `.tangled/workflows/${id}`
	}
});

const responseError = (status: number, error: string, message: string) =>
	new ClientResponseError({ status, headers: new Headers(), data: { error, message } });

const row = (id: number, key: string, value = ""): CustomInput => ({ id, key, value });

describe("isManual", () => {
	it("keeps workflows that declare a manual trigger", () => {
		expect(isManual(workflow("deploy.yml", [MANUAL]))).toBe(true);
		expect(isManual(workflow("push.yml", ["org.tangled.event.push"]))).toBe(false);
	});
});

describe("commitOf", () => {
	it("reads the commit the definitions resolved to", () => {
		expect(commitOf([workflow("deploy.yml", [MANUAL])])).toBe(SHA);
		expect(commitOf([])).toBeUndefined();
	});
});

describe("inputError", () => {
	it("needs a name once a value is set", () => {
		expect(inputError(row(0, ""), [])).toBeUndefined();
		expect(inputError(row(0, "", "x"), [])).toBe("Add a name for this value");
	});

	it("suggests a valid env name", () => {
		expect(inputError(row(0, "dry-run"), [])).toBe(
			"Use letters, digits and underscores, like dry_run"
		);
		expect(inputError(row(0, "1st"), [])).toBe(
			"Use letters, digits and underscores, like _1st"
		);
	});

	it("catches names that collide after upper-casing", () => {
		const rows = [row(0, "env"), row(1, "ENV")];
		expect(inputError(rows[0], rows)).toBeUndefined();
		expect(inputError(rows[1], rows)).toBe("Same name as another input");
	});
});

describe("triggerInputs", () => {
	it("sends named rows with trimmed names", () => {
		expect(triggerInputs([row(0, " extra ", "1"), row(1, "", "")])).toEqual([
			{ key: "extra", value: "1" }
		]);
	});
});

describe("envName", () => {
	it("matches the spindle's naming", () => {
		expect(envName("dry_run")).toBe("TANGLED_INPUT_DRY_RUN");
	});
});

describe("runError", () => {
	it("flags a branch that moved", () => {
		expect(
			runError(
				responseError(
					500,
					"Generic",
					`failed to trigger pipeline: ref refs/heads/main does not contain commit ${SHA}`
				),
				"main"
			)
		).toEqual({ message: "main moved while this was open", stale: true });
	});

	it("explains an empty selection", () => {
		expect(
			runError(responseError(400, "InvalidRequest", "no workflows to run"), "main").message
		).toBe("None of the selected workflows can run on this commit");
	});

	it("explains missing access", () => {
		expect(runError(responseError(403, "AccessControl", "nope"), "main").message).toBe(
			"You need push access to run workflows here"
		);
	});
});

describe("definitionsError", () => {
	it("names the workflow file that doesn't parse", () => {
		const message =
			"loading pipeline: parsing workflow build.yml: yaml: line 2: did not find expected key";
		expect(definitionsError(responseError(500, "Generic", message), "main")).toEqual({
			message: "build.yml on main isn't a valid workflow",
			details: message
		});
	});

	it("explains a missing branch", () => {
		expect(definitionsError(responseError(404, "RefNotFound", "x"), "gone").message).toBe(
			"gone no longer exists"
		);
	});
});
