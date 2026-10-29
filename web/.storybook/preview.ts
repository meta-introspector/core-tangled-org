import "#lib/twMergeConfig.ts";
import type { Preview } from "@storybook/sveltekit";
import { withThemeByDataAttribute } from "@storybook/addon-themes";
import MockAuth, { type MockAuthParam } from "./MockAuth.svelte";
import MockNotifications, { type MockNotificationsParam } from "./MockNotifications.svelte";
import BoneCaptureDecorator from "./BoneCaptureDecorator.svelte";

// Load the app's global styles (Tailwind + theme tokens) so components
// render with real styling inside Storybook.
import "../src/app.css";

const preview: Preview = {
	decorators: [
		withThemeByDataAttribute({
			themes: { light: "light", dark: "dark" },
			defaultTheme: "light",
			attributeName: "data-theme"
		}),
		(_story, context) => ({
			Component: MockAuth,
			props: { auth: context.parameters.auth as MockAuthParam }
		}),
		(_story, context) => ({
			Component: MockNotifications,
			props: { notifications: context.parameters.notifications as MockNotificationsParam }
		}),
		(Story, { id, parameters }) => {
			void Story;
			return {
				Component: BoneCaptureDecorator,
				props: { name: id, class: parameters.bones?.class }
			};
		}
	],
	parameters: {
		// the two swatches are --color-background-canvas in each mode, so the
		// backdrop matches the app instead of Storybook's grey
		backgrounds: {
			options: {
				light: { name: "Light", value: "#f5f5f5" },
				dark: { name: "Dark", value: "#0a0a0a" }
			}
		},

		sveltekit_experimental: {
			navigation: { afterNavigate: {} }
		},

		controls: {
			matchers: {
				color: /(background|color)$/i,
				date: /Date$/i
			}
		},

		a11y: {
			// 'todo' - show a11y violations in the test UI only
			// 'error' - fail CI on a11y violations
			// 'off' - skip a11y checks entirely
			test: "todo"
		}
	},

	initialGlobals: {
		backgrounds: { value: "light" }
	}
};

export default preview;
