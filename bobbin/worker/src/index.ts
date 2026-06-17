import { Container } from "@cloudflare/containers";

export interface Env {
  BOBBIN: DurableObjectNamespace<BobbinContainer>;
  BOBBIN_HYDRANT_URL: string;
  BOBBIN_SLINGSHOT_URL: string;
  BOBBIN_LOG: string;
}

export class BobbinContainer extends Container {
  defaultPort = 8090;
  enableInternet = true;
  // Bobbin maintains an in-memory index rebuilt from Hydrant replay on every
  // restart, so we want to avoid sleeping where possible. Override
  // onActivityExpired() to keep the container alive indefinitely.
  sleepAfter = "24h";

  onActivityExpired(): boolean {
    // Keep the container running; bobbin's in-memory index is expensive to rebuild.
    return true;
  }

  onError(error: Error) {
    console.error("bobbin container error:", error);
  }
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const container = env.BOBBIN.getByName("primary");
    await container.startAndWaitForPorts({
      startOptions: {
        envVars: {
          BOBBIN_HYDRANT_URL: env.BOBBIN_HYDRANT_URL,
          BOBBIN_SLINGSHOT_URL: env.BOBBIN_SLINGSHOT_URL,
          BOBBIN_LOG: env.BOBBIN_LOG,
          BOBBIN_LOG_FORMAT: "json",
        },
      },
    });
    return container.fetch(request);
  },
} satisfies ExportedHandler<Env>;
