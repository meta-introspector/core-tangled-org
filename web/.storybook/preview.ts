import type { Preview } from "@storybook/sveltekit";

// Load the global CSS of the app (Tailwind and theme tokens) so components
// look correct inside Storybook.
import "../src/app.css";

const preview: Preview = {
	parameters: {
		controls: {
			matchers: {
				color: /(background|color)$/i,
				date: /Date$/i
			}
		},

		a11y: {
			// 'todo': show accessibility problems only in the test UI.
			// 'error': CI does not pass if it finds an accessibility problem.
			// 'off': the tool does not do accessibility checks.
			test: "todo"
		}
	}
};

export default preview;
