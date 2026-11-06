import { expect, test, type Page } from "@playwright/test";
import { mkdirSync, writeFileSync } from "node:fs";

import { repos } from "../harness/api";
import { authFile, browserLaunch, config, seeded } from "../harness/config";
import { push } from "../harness/git";
import { get, until, xrpc } from "../harness/net";

const OUT = process.env.DEMO_OUT!;
const alice = seeded.alice;
const NAME = "ci-demo";

const build = `engine: dummy
when:
  - event: ["push", "manual"]
    branch: ["main"]
steps:
  - name: build
    command: echo "building for $TANGLED_INPUT_TARGET"
  - name: test
    command: echo "tests ok"
`;
const deploy = `engine: dummy
when:
  - event: manual
steps:
  - name: deploy
    command: echo "deploying to $TANGLED_INPUT_ENVIRONMENT"
`;
const lint = `engine: dummy
when:
  - event: push
    branch: ["main"]
steps:
  - name: lint
    command: echo "lint ok"
`;

const repoDid = async (): Promise<string> => {
	const found = await get(
		xrpc(config.pdsUrl, "com.atproto.repo.getRecord", {
			repo: alice.did,
			collection: "org.tangled.repo.declaration",
			rkey: NAME
		})
	);
	if (found.status === 200) return found.body.value.repo;
	const made = await repos.create(alice, NAME, { spindle: config.spindleDid });
	return made.did;
};

test.use({ launchOptions: { ...browserLaunch, slowMo: 250 } });

let n = 0;
const shot = async (page: Page, name: string, options: { fullPage?: boolean } = {}) => {
	n++;
	await page.waitForTimeout(900);
	await page.screenshot({ path: `${OUT}/${String(n).padStart(2, "0")}-${name}.png`, ...options });
};

test("manual runs demo", async ({ browser }) => {
	test.setTimeout(300_000);
	mkdirSync(OUT, { recursive: true });
	const did = await repoDid();
	await push(alice, did, {
		".tangled/workflows/build.yml": build,
		".tangled/workflows/deploy.yml": deploy,
		".tangled/workflows/lint.yml": lint,
		"README.md": `# ci-demo\n\npushed ${new Date().toISOString()}\n`
	});
	await push(
		alice,
		did,
		{
			".tangled/workflows/build.yml": lint,
			".tangled/workflows/deploy.yml": lint,
			"docs.md": `docs ${Date.now()}\n`
		},
		{ branch: "no-manual", base: "main" }
	);
	await until("spindle indexes the repo", 60_000, async () => {
		const { status } = await get(
			xrpc(config.spindleUrl, "org.tangled.ci.queryPipelines", { repo: did })
		);
		return [status === 200, `status ${status}`];
	});

	const context = await browser.newContext({
		storageState: authFile(alice),
		viewport: { width: 1280, height: 860 },
		recordVideo: { dir: `${OUT}/video`, size: { width: 1280, height: 860 } }
	});
	const page = await context.newPage();
	const base = `/${alice.handle}/${NAME}/pipelines`;
	await page.goto(base);
	const runButton = page.getByTestId("setRunning");
	await expect(runButton).toBeVisible({ timeout: 30_000 });
	await shot(page, "pipelines-list");

	await runButton.click();
	const dialog = page.getByTestId("runWorkflowDialog");
	await expect(dialog.getByText(/manual workflows? selected/)).toBeVisible({ timeout: 30_000 });
	await shot(page, "dialog-open");

	const forId = await dialog.locator("label", { hasText: "Workflows" }).first().getAttribute("for");
	await page.locator(`[id="${forId}"]`).click();
	await shot(page, "workflow-picker");
	await page.keyboard.press("Escape");
	await expect(dialog).toBeVisible();

	await dialog.getByRole("button", { name: "Add input" }).click();
	await dialog.getByLabel("Input name").last().fill("environment");
	await dialog.getByLabel(/^Value of/).last().fill("staging");
	await dialog.getByRole("button", { name: "Add input" }).click();
	await dialog.getByLabel("Input name").last().fill("2bad name");
	await dialog.getByLabel(/^Value of/).last().click();
	await shot(page, "inputs-with-validation");
	await dialog.getByRole("button", { name: "Remove input" }).last().click();
	await dialog.getByRole("button", { name: "Add input" }).click();
	await dialog.getByLabel("Input name").last().fill("target");
	await dialog.getByLabel(/^Value of/).last().fill("x86_64-linux");
	await shot(page, "inputs-filled");

	await dialog.getByTestId("run").or(page.getByTestId("run")).first().click();
	await page.waitForURL(/\/pipelines\/[^/]+\/workflow\//, { timeout: 30_000 });
	await shot(page, "after-run");
	await expect(page.getByText("Passed")).toHaveCount(2, { timeout: 60_000 });
	const pipelineId = page.url().match(/pipelines\/([^/]+)\/workflow/)![1];
	await page.getByRole("button", { name: /^build/ }).first().click().catch(() => {});
	await shot(page, "build-log");
	await page.getByText("deploy.yml").click();
	await page.waitForTimeout(1000);
	await page.getByRole("button", { name: /^deploy/ }).first().click().catch(() => {});
	await shot(page, "deploy-log");
	const got = await get(
		xrpc(config.spindleUrl, "org.tangled.ci.getPipeline", { repo: did, pipeline: pipelineId })
	);
	writeFileSync(`${OUT}/pipeline.json`, JSON.stringify(got.body, null, 2));

	await page.goto(`${base}`);
	await page.getByText("Manual", { exact: true }).first().click().catch(() => {});
	await page.waitForTimeout(1500);
	await shot(page, "pipelines-manual-filter");

	await page.getByTestId("setRunning").click();
	await expect(dialog).toBeVisible();
	await expect(dialog.getByText(/manual workflows? selected/)).toBeVisible({ timeout: 30_000 });
	const branchId = await dialog.locator("label", { hasText: "Branch" }).first().getAttribute("for");
	await page.locator(`[id="${branchId}"]`).click();
	await page.waitForTimeout(900);
	await shot(page, "branch-picker");
	await page.keyboard.type("no-manual");
	await page.waitForTimeout(300);
	await page.keyboard.press("Enter");
	await expect(dialog.getByText("can be triggered")).toBeVisible({ timeout: 30_000 });
	await shot(page, "dialog-other-branch");
	await page.keyboard.press("Escape");

	await context.close();

	const mobile = await browser.newContext({
		storageState: authFile(alice),
		viewport: { width: 390, height: 844 },
		deviceScaleFactor: 2,
		isMobile: true,
		hasTouch: true,
		recordVideo: { dir: `${OUT}/video-mobile`, size: { width: 390, height: 844 } }
	});
	const phone = await mobile.newPage();
	await phone.goto(base);
	await phone.getByRole("button", { name: /Run workflow|Run a workflow manually/ }).first().click({ timeout: 30_000 });
	await expect(phone.getByTestId("runWorkflowDialog").getByText(/manual workflows? selected/)).toBeVisible({
		timeout: 30_000
	});
	await shot(phone, "mobile-dialog");
	await mobile.close();
});
