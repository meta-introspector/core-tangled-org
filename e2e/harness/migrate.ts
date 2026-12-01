import { config } from "./config";
import { component, testid, where, within, type Ctx } from "./vocabulary";

export const migrate = where("the migrate page", () => "/repo/migrate");
export const stubRepo = "https://github.tngl.boltless.dev/octostub/fresh.git";
export const gitUrlMethod = within(component("MethodPicker"), testid("select", { value: "url" }));
export const gitUrlField = testid("url");
export const importName = testid("repoConfigName");
export const fetchDetails = testid("fetchDetails");
export const startMigration = testid("importUrl");
export const fetched = testid("remoteBranchNotice");
export const authorizeInline = testid("authorizeMigrator");

export const grantTheMigrator = async (ctx: Ctx) => {
	await ctx.page.waitForURL((url) => url.host.startsWith("pds."));
	await ctx.page.locator("input[type=password]").fill(config.password);
	await ctx.page.getByRole("button", { name: "Sign in", exact: true }).click();
	await ctx.page.getByRole("button", { name: "Authorize", exact: true }).click();
	await ctx.page.waitForURL((url) => url.origin === config.webUrl);
	await ctx.settle();
};
