// storybook's sveltekit framework mocks $app/navigation as kit 2 shaped it. until it ships
// kit 3 mocks (storybook 11), this adds what kit 3 added over it: refreshAll, which
// replaces invalidateAll
export * from "@storybook/sveltekit/internal/mocks/app/navigation";
import { invalidateAll } from "@storybook/sveltekit/internal/mocks/app/navigation";

export const refreshAll = invalidateAll;
