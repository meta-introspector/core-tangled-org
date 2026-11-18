{
  config,
  lib,
  pkgs,
  ...
}: let
  cfg = config.services.tangled.spindle;
in
  with lib; {
    options = let
      limitOption = default: description:
        mkOption {
          type = types.int;
          inherit default;
          description = "${description} Zero is unlimited.";
        };
      quotaOptions = plural: one: cacheDefault: {
        cacheStorageMiB = limitOption cacheDefault "Default cache storage limit for ${plural} in MiB, for nix cache paths and `cache:` entries together.";
        workflows = limitOption 0 "Default concurrent workflows limit for ${plural}.";
        vCPUs = limitOption 0 "Default vCPU limit for ${plural}.";
        memoryMiB = limitOption 0 "Default memory limit for ${plural} in MiB.";
        diskMiB = limitOption 0 "Default disk limit for ${plural} in MiB.";
        ciMinutesMonthly = limitOption 0 "Default CI minutes per calendar month (UTC) for ${plural}.";
        workflowVCPUs = limitOption 0 "Default vCPUs a single workflow of ${one} may ask for, checked against the workflow alone and never summed.";
        workflowMemoryMiB = limitOption 0 "Default memory in MiB a single workflow of ${one} may ask for, checked against the workflow alone and never summed.";
        workflowDiskMiB = limitOption 0 "Default disk in MiB a single workflow of ${one} may ask for, checked against the workflow alone and never summed.";
      };
      processOptions = {
        package = mkOption {
          type = types.package;
          description = "Package to use for the spindle";
        };

        server = {
          listenAddr = mkOption {
            type = types.str;
            default = "0.0.0.0:6555";
            description = "Address to listen on";
          };

          metricsListenAddr = mkOption {
            type = types.str;
            default = "127.0.0.1:9091";
            description = "Address for the metrics server to listen on";
          };

          dbPath = mkOption {
            type = types.path;
            default = "/var/lib/spindle/spindle.db";
            description = "Path to the database file";
          };

          repoDir = mkOption {
            type = types.path;
            default = "/var/lib/spindle/repos";
            description = "Path where synced git repositories live";
          };

          hostname = mkOption {
            type = types.str;
            example = "my.spindle.com";
            description = "Hostname for the server (required)";
          };

          plcUrl = mkOption {
            type = types.str;
            default = "https://plc.directory";
            description = "atproto PLC directory";
          };

          liarPds = mkOption {
            type = types.str;
            default = "";
            example = "https://pds2.mock.tangled.org";
            description = "PDS holding the records of accounts that haven't moved them to their own PDS yet, read for a repo declaration their own PDS doesn't have";
          };

          fosterKnot = mkOption {
            type = types.str;
            default = "";
            example = "https://knot2.mock.tangled.org";
            description = "Knot holding the manifests of repos whose own knot doesn't have them yet, read before treating a missing manifest as the repo being gone";
          };

          jetstreamEndpoint = mkOption {
            type = types.str;
            default = "wss://jetstream1.us-west.bsky.network/subscribe";
            description = "Jetstream endpoint to subscribe to";
          };

          dev = mkOption {
            type = types.bool;
            default = false;
            description = "Enable development mode (disables signature verification)";
          };

          owner = mkOption {
            type = types.str;
            example = "did:plc:qfpnj4og54vl56wngdriaxug";
            description = "DID of owner (required)";
          };

          admins = mkOption {
            type = types.listOf types.str;
            default = [];
            example = ["did:plc:qfpnj4og54vl56wngdriaxug"];
            description = "DIDs that can manage the allow-list, bans, quotas and invite codes, besides the owner.";
          };

          admission = mkOption {
            type = types.enum ["closed" "open"];
            default = "closed";
            description = "Who the spindle runs CI for. closed serves only the owner, admins and the allow-list, open serves anyone who isn't banned.";
          };

          maxJobCount = mkOption {
            type = types.int;
            default = 2;
            example = 5;
            description = "Maximum number of concurrent jobs to run";
          };

          priorityKnots = mkOption {
            type = types.listOf types.str;
            default = [];
            example = ["knot1.tangled.sh" "did:web:knot2.example.com"];
            description = "Knots, as hosts or did:web dids, whose repos get repo job workers and notify slots no other knot can use. Empty gives nobody priority.";
          };

          notifySlots = mkOption {
            type = types.ints.positive;
            default = 64;
            example = 128;
            description = "Notify events from knots that fetch or sync at once. One knot can use all but an eighth of them while no other knot is waiting, and gets an equal share once others are.";
          };

          priorityNotifySlots = mkOption {
            type = types.ints.unsigned;
            default = 0;
            example = 16;
            description = "Notify slots only the priority knots can use, on top of their share of the pool. 0 means a quarter of notifySlots.";
          };

          corsOrigins = mkOption {
            type = types.listOf types.str;
            default = ["*"];
            example = ["https://tangled.org"];
            description = "Origins browsers may call the xrpc api from, \"*\" allows any. Empty disables CORS.";
          };

          secrets = {
            provider = mkOption {
              type = types.str;
              default = "sqlite";
              description = "Backend to use for secret management, valid options are 'sqlite', and 'openbao'.";
            };

            openbao = {
              proxyAddr = mkOption {
                type = types.str;
                default = "http://127.0.0.1:8200";
                description = "Address of the OpenBAO proxy server";
              };
              mount = mkOption {
                type = types.str;
                default = "spindle";
                description = "Mount path in OpenBAO to read secrets from";
              };
            };
          };

          hydrant.dir = mkOption {
            type = types.path;
            default = "/var/lib/spindle/hydrant";
            description = "Directory for the embedded hydrant that backfills repo records, holding its database, api socket and cursor";
          };
        };

        artifactStores = {
          disk.dir = mkOption {
            type = types.path;
            default = "/var/log/spindle";
            description = "Root directory for disk artifacts";
          };

          s3.bucket = mkOption {
            type = types.str;
            default = "tangled-logs";
            description = "S3 bucket for artifacts";
          };

          s3.region = mkOption {
            type = types.str;
            default = "us-east-1";
            description = "AWS region for the artifact bucket";
          };
        };

        cache = {
          backend = mkOption {
            type = with types; nullOr (enum ["disk" "s3"]);
            default = null;
            description = "Backend of the CI cache. Null leaves SPINDLE_CACHE_* to the environment.";
          };

          diskDir = mkOption {
            type = with types; nullOr str;
            default = null;
            description = "Directory of the disk backend. A mill and its local executors sharing a store must all set the same one.";
          };

          storeId = mkOption {
            type = with types; nullOr str;
            default = null;
            description = "Identity of a cache store shared by a mill and its executors.";
          };

          maxBytes = mkOption {
            type = with types; nullOr ints.unsigned;
            default = null;
            example = 100 * 1000 * 1000 * 1000;
            description = "Bytes kept across the whole CI cache. Least recently used entries are evicted past it. Zero is unlimited.";
          };
        };

        pipelines = {
          workflowTimeout = mkOption {
            type = types.str;
            default = "5m";
            description = "Timeout for a whole workflow, covering the wait for a concurrency slot, setup, and every step in it";
          };

          nixery = {
            nixery = mkOption {
              type = types.str;
              default = "nixery.tangled.sh"; # note: this is *not* on tangled.org yet
              description = "Nixery instance to use";
            };

            maxJobMemoryMb = mkOption {
              type = types.int;
              default = 6144;
              description = "Memory limit per nixery workflow container in MiB (default 6 GiB)";
            };
            maxConcurrentWorkflows = mkOption {
              type = types.int;
              default = 8;
              description = "Maximum number of nixery workflows running simultaneously. Zero disables this limit.";
            };
          };

          microvm = {
            enableKVM = mkOption {
              type = types.bool;
              default = true;
              description = "Enable KVM hardware acceleration";
            };

            imageDir = mkOption {
              type = types.str;
              default = "/var/lib/spindle/images";
              description = "Directory containing microVM image spec JSONs or image spec directories";
            };
            overlayDir = mkOption {
              type = types.str;
              default = "/tmp";
              description = "Directory to store microVM temporary overlay files";
            };
            defaultImage = mkOption {
              type = types.str;
              default = "nixos";
              description = "Default microVM image spec to use if none is specified in workflow";
            };
            agentPort = mkOption {
              type = types.port;
              default = 10240;
              description = "Host vsock port the microVM agent connects back to";
            };

            limits = {
              total = {
                memoryMiB = mkOption {
                  type = types.int;
                  default = 0;
                  description = "Maximum declared guest memory in MiB allowed across all running microVM workflows. Zero disables this limit.";
                };
                vcpus = mkOption {
                  type = types.int;
                  default = 0;
                  description = "Maximum declared vCPUs allowed across all running microVM workflows. Zero disables this limit.";
                };
                diskMiB = mkOption {
                  type = types.int;
                  default = 0;
                  description = "Maximum declared disk in MiB allowed across all running microVM workflows. Zero disables this limit.";
                };
              };

              workflow = {
                memoryMiB = mkOption {
                  type = types.int;
                  default = 0;
                  description = "Maximum declared guest memory in MiB allowed for a single microVM workflow. Zero disables this limit.";
                };
                vcpus = mkOption {
                  type = types.int;
                  default = 0;
                  description = "Maximum declared vCPUs allowed for a single microVM workflow. Zero disables this limit.";
                };
                diskMiB = mkOption {
                  type = types.int;
                  default = 0;
                  description = "Maximum declared disk in MiB allowed for a single microVM workflow. Zero disables this limit.";
                };
              };
            };

            cgroup = {
              enable = mkOption {
                type = types.bool;
                default = false;
                description = "Enable cgroup v2 containment for microVM processes.";
              };
              parent = mkOption {
                type = types.str;
                default = "self";
                description = "Parent cgroup for microVM workflow cgroups. Use 'self' to resolve the spindle service cgroup.";
              };
              pidsMax = mkOption {
                type = types.int;
                default = 4096;
                description = "Maximum number of processes allowed in each microVM workflow cgroup.";
              };
              swapMaxMiB = mkOption {
                type = types.int;
                default = 0;
                description = "Maximum swap in MiB allowed in each microVM workflow cgroup. Zero disables swap.";
              };
              supervisorMinMiB = mkOption {
                type = types.int;
                default = 512;
                description = ''
                  Amount of memory in MiB that will be protected by the cgroup for the spindle
                  (allowing it to not get OOMed first.)
                '';
              };
            };

            debugSsh = {
              enable = mkOption {
                type = types.bool;
                default = false;
                description = ''
                  Enable the debug ssh server that lets authorized users ssh into a
                  failed microVM to debug it.
                '';
              };
              listenAddr = mkOption {
                type = types.str;
                default = "0.0.0.0:2222";
                example = "0.0.0.0:2225";
                description = "Address for the debug ssh server to listen on.";
              };
              host = mkOption {
                type = types.str;
                default = "";
                example = "127.0.0.1";
                description = "Host reached from the SSH jump host.";
              };
              jumpHost = mkOption {
                type = types.str;
                default = "";
                example = "spindle.example.com";
                description = "SSH jump host used in the printed debug command.";
              };
              hostKeyPath = mkOption {
                type = with types; nullOr path;
                default = null;
                example = "/var/lib/spindle/debug_ssh_host_key";
                description = ''
                  Path to the ssh host key for the debug server. If null, one is generated
                  once and persisted next to the spindle db.
                '';
              };
              gracePeriod = mkOption {
                type = types.str;
                default = "5m";
                description = ''
                  How long a failed workflow's microVM is kept alive for the user to ssh in.
                '';
              };
            };
          };

          namespace = {
            enable = mkOption {
              type = types.bool;
              default = false;
              description = "Enable the Namespace engine, running workflows in each repo owner's Namespace workspace via OIDC.";
            };

            workflowTimeout = mkOption {
              type = types.str;
              default = "30m";
              description = "Maximum duration for a Namespace workflow.";
            };

            defaultMachine = mkOption {
              type = types.str;
              default = "linux/amd64:2x4";
              description = "Default Namespace machine shape when a workflow does not pick one.";
            };

            computeEndpoint = mkOption {
              type = types.str;
              default = "https://us.compute.namespaceapis.com";
              description = "Namespace compute API endpoint.";
            };

            defaultImage = mkOption {
              type = types.str;
              default = "docker.io/nixos/nix:latest";
              description = "Default Linux OCI image for Namespace workflows.";
            };

            iamEndpoint = mkOption {
              type = types.str;
              default = "https://iam.namespaceapis.com";
              description = "Namespace IAM API endpoint.";
            };
          };

          nixCache = {
            readUrls = mkOption {
              type = types.listOf types.str;
              default = [];
              example = ["https://cache.nixos.org" "http://ncps.internal:8501"];
              description = "Nix binary cache URLs the Spindle guest should read from, http or https only. They replace cache.nixos.org, so list it too or guests build everything from source.";
            };

            trustedPublicKeys = mkOption {
              type = types.listOf types.str;
              default = [];
              example = ["internal-1:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="];
              description = "Public keys trusted for the configured Nix binary caches.";
            };

            uploadUrl = mkOption {
              type = types.str;
              default = "";
              example = "local";
              description = "Optional cache upload URL used by live cache import paths.";
            };

            sharePrivateBuilds = mkOption {
              type = types.bool;
              default = false;
              description = "Upload private repositories' builds to uploadUrl too. Every repository reads that cache, so this shows a private repository's builds to all of them.";
            };

            requireSignedUploads = mkOption {
              type = types.bool;
              default = false;
              description = "Require uploaded narinfos to have a signature from a configured trusted public key.";
            };

            attic = {
              url = mkOption {
                type = types.str;
                default = "";
                example = "http://127.0.0.1:8080";
                description = "atticd URL. Every repository gets its own cache there. Cannot be combined with uploadUrl. Executors need it too, to reach attic.";
              };

              keyPath = mkOption {
                type = types.nullOr types.str;
                default = null;
                example = "/var/lib/secrets/spindle-attic.pem";
                description = "PEM file holding the RSA private key that signs attic tokens. atticd only needs the public half. Set together with url, except on executors.";
              };

              maxMiB = mkOption {
                type = types.ints.unsigned;
                default = 0;
                example = 512000;
                description = "MiB all repository caches may hold together, counted by uncompressed size. Least recently used paths nothing else in the cache references are evicted past it. Zero is no cap.";
              };

              runUploadMiB = mkOption {
                type = types.ints.unsigned;
                default = 32768;
                example = 4096;
                description = "Raw NAR MiB one run may upload to a repository cache without a limit; with one, twice the limit. Zero is no cap.";
              };

              retention = mkOption {
                type = types.str;
                default = "336h";
                example = "720h";
                description = "Paths unused for this long are evicted from repository caches. Zero turns it off.";
              };
            };
          };
        };

        tracing = {
          endpoint = mkOption {
            type = types.str;
            default = "";
            description = "OpenTelemetry collector endpoint (empty disables tracing)";
          };

          serviceName = mkOption {
            type = types.str;
            default = "spindle";
            description = "OpenTelemetry service name";
          };

          sampleRatio = mkOption {
            type = types.number;
            default = 1.0;
            description = "Fraction of traces to sample";
          };

          insecure = mkOption {
            type = types.bool;
            default = false;
            description = "Use plaintext OTLP/HTTP";
          };
        };

        logging = {
          format = mkOption {
            type = types.enum ["text" "json"];
            default = "text";
            description = "Local structured log format";
          };

          endpoint = mkOption {
            type = types.str;
            default = "";
            description = "OpenTelemetry log collector endpoint (empty disables export)";
          };

          serviceName = mkOption {
            type = types.str;
            default = "spindle";
            description = "OpenTelemetry log service name";
          };

          insecure = mkOption {
            type = types.bool;
            default = false;
            description = "Use plaintext OTLP/HTTP for logs";
          };
        };

        quota = {
          user = quotaOptions "users" "a user" 5120;
          repo = quotaOptions "repositories" "a repository" 0;
        };

        environmentFile = mkOption {
          type = with types; nullOr path;
          default = null;
          example = "/etc/spindle.env";
          description = ''
            Additional environment file as defined in {manpage}`systemd.exec(5)`.

            Sensitive secrets such as {env}`AWS_SECRET_ACCESS_KEY`,
            {env}`AWS_ACCESS_KEY_ID`, {env}`AWS_REGION`
            may be passed to the service
            without making them world readable in the nix store.
          '';
        };

        oidc = {
          issuer = mkOption {
            type = types.str;
            default = "";
            example = "https://tokens.spindle.tangled.sh";
            description = "OIDC issuer origin; the iss claim of CI ID tokens minted for workflows that declare an audience. empty disables minting";
          };

          keyPath = mkOption {
            type = types.str;
            default = "";
            example = "/var/lib/secrets/spindle-oidc.pem";
            description = "PEM file holding the EC P-256 signing key. required when issuer is set";
          };

          keyId = mkOption {
            type = types.str;
            default = "";
            description = "kid of minted tokens. defaults to the RFC 7638 thumbprint of the key";
          };
        };
      };

      localServiceType = name:
        types.submodule ({config, ...}: {
          options =
            processOptions
            // {
              generateToken = mkOption {
                type = types.bool;
                default = false;
                description = "Generate the token file once at a persistent path.";
              };

              millUrl = mkOption {
                type = types.str;
                default = "ws://127.0.0.1:6555/mill";
                description = "Mill URL used by this executor.";
              };

              seats = mkOption {
                type = types.ints.positive;
                default = 4;
                description = "Jobs this executor may run at once.";
              };

              stateDirectory = mkOption {
                type = types.str;
                default = "spindle-executor-${name}";
                description = "State directory used by this executor.";
              };
            };

          config = mkMerge [
            {
              package = mkDefault cfg.package;
              server = mkDefault cfg.server;
              artifactStores = mkDefault cfg.artifactStores;
              cache = mkDefault cfg.cache;
              pipelines = mkDefault cfg.pipelines;
              environmentFile = mkDefault cfg.environmentFile;
              tracing = mkDefault cfg.tracing;
              logging = mkDefault cfg.logging;
              quota = mkDefault cfg.quota;
            }
            {
              server.listenAddr = mkOverride 900 "127.0.0.1:0";
              server.dbPath = mkOverride 900 "/var/lib/${config.stateDirectory}/spindle.db";
              server.repoDir = mkOverride 900 "/var/lib/${config.stateDirectory}/repos";
              server.hostname = mkOverride 900 name;
              server.owner = mkOverride 900 "";
              # a colocated executor cannot share the mill's metrics port; opt in per executor
              server.metricsListenAddr = mkOverride 900 "";
              pipelines.microvm.debugSsh.listenAddr = mkOverride 900 "127.0.0.1:${toString cfg.mill.debugExecutorPort}";
            }
          ];
        });

      executorType = types.submodule ({name, ...}: {
        options = {
          tokenFile = mkOption {
            type = types.str;
            description = "File containing this executor's token.";
          };

          labels = mkOption {
            type = types.listOf types.str;
            default = [];
            description = "Labels this executor may use.";
          };

          localService = mkOption {
            type = with types; nullOr (localServiceType name);
            default = null;
            description = "Service running this executor on the mill host.";
          };
        };
      });

      dedicatedExecutorType = types.submodule {
        options = {
          name = mkOption {
            type = types.str;
            description = "Name registered for this executor.";
          };

          millUrl = mkOption {
            type = types.str;
            description = "Mill URL used by this executor.";
          };

          tokenFile = mkOption {
            type = types.str;
            description = "File containing this executor's token.";
          };

          labels = mkOption {
            type = types.listOf types.str;
            default = [];
            description = "Labels this executor may use.";
          };

          seats = mkOption {
            type = types.ints.positive;
            default = 4;
            description = "Jobs this executor may run at once.";
          };
        };
      };
    in {
      services.tangled.spindle =
        processOptions
        // {
          enable = mkOption {
            type = types.bool;
            default = false;
            description = "Enable a tangled spindle";
          };

          role = mkOption {
            type = types.enum ["standalone" "mill" "executor"];
            default = "standalone";
            description = "How the main spindle runs.";
          };

          keyPath = mkOption {
            type = types.nullOr types.str;
            default = null;
            example = "/var/lib/secrets/spindle-key.pem";
            description = ''
              PEM file holding the EC P-256 key behind the spindle's did:web document.
              Required unless the role is executor. The spindle never generates it, make one with
              {command}`openssl ecparam -name prime256v1 -genkey -noout -out spindle-key.pem`.
            '';
          };

          contact.email = mkOption {
            type = types.nullOr types.str;
            default = null;
            example = "admin@spindle.example.com";
            description = "Operator contact email, served by `org.tangled.spindle.describeSpindle`. Required unless the role is executor.";
          };

          links = {
            privacyPolicy = mkOption {
              type = types.nullOr types.str;
              default = null;
              description = "Privacy policy URL, served by `org.tangled.spindle.describeSpindle`.";
            };

            termsOfService = mkOption {
              type = types.nullOr types.str;
              default = null;
              description = "Terms of service URL, served by `org.tangled.spindle.describeSpindle`.";
            };
          };

          logsAddr = mkOption {
            type = types.nullOr types.str;
            default = null;
            example = "logs.spindle.example.com:3333";
            description = ''
              `host:port` of a cilogs SSH server that follows this spindle's runs. When a push schedules a
              pipeline, the spindle answers the knot with {command}`ssh -t -p <port> <host> <repo> <commit>`,
              which the knot prints in the push output. Unused when the role is executor.
            '';
          };

          allowList = mkOption {
            type = types.listOf (types.strMatching "did:[a-z0-9]+:[A-Za-z0-9._:-]+");
            default = [];
            example = ["did:plc:qfpnj4og54vl56wngdriaxug"];
            description = ''
              DIDs added to the allow-list every time the spindle starts, so they can run CI while
              admission is closed. Entries are never removed, so ones added with
              {command}`spindle allowlist add`, an invite or the xrpc calls stay.
            '';
          };

          executor = mkOption {
            type = with types; nullOr dedicatedExecutorType;
            default = null;
            description = "Settings used when the main spindle runs as an executor.";
          };

          mill = {
            artifactStore = mkOption {
              type = types.enum ["disk" "s3"];
              default = "s3";
              description = "Artifact store shared by the mill and its executors.";
            };

            drainTimeout = mkOption {
              type = types.ints.positive;
              default = 1200;
              description = "Seconds an executor waits for running jobs to finish before stopping.";
            };

            executors = mkOption {
              type = types.attrsOf executorType;
              default = {};
              description = "Executors allowed to connect to this mill.";
            };

            jumpListenAddr = mkOption {
              type = types.str;
              default = "";
              example = "0.0.0.0:22";
              description = "Address for the mill's restricted debug SSH jump server.";
            };

            jumpHostKeyPath = mkOption {
              type = with types; nullOr path;
              default = null;
              example = "/var/lib/spindle/debug_jump_host_key";
              description = "Path to the debug SSH jump server host key.";
            };

            debugExecutorPort = mkOption {
              type = types.port;
              default = 2223;
              description = "Private debug SSH port shared by executors.";
            };

            maxJumpConnections = mkOption {
              type = types.ints.positive;
              default = 128;
              description = "Maximum concurrent connections to the mill's debug SSH jump server.";
            };
          };
        };
    };
    config = let
      deps = [
        pkgs.git
        pkgs.qemu
        pkgs.e2fsprogs
        pkgs.slirp4netns
        pkgs.iproute2
        pkgs.util-linux
        config.nix.package
      ];
      localExecutors = filterAttrs (_: executor: executor.localService != null) cfg.mill.executors;
      localServices = mapAttrs (_: executor: executor.localService) localExecutors;
      localAgentPorts = mapAttrsToList (_: service: service.pipelines.microvm.agentPort) localServices;
      localStateDirectories = mapAttrsToList (_: service: service.stateDirectory) localServices;
      localDbPaths = mapAttrsToList (_: service: toString service.server.dbPath) localServices;
      localRepoDirs = mapAttrsToList (_: service: toString service.server.repoDir) localServices;
      metricsServices = filterAttrs (_: service: service.server.metricsListenAddr != "") localServices;
      localMetricsListenAddrs = mapAttrsToList (_: service: service.server.metricsListenAddr) metricsServices;
      debugServices = filterAttrs (_: service: service.pipelines.microvm.debugSsh.enable) localServices;
      localDebugSshListenAddrs =
        mapAttrsToList (_: service: service.pipelines.microvm.debugSsh.listenAddr) debugServices;
      hasRegistrations = cfg.role == "mill" && cfg.mill.executors != {};
      isDedicatedExecutor = cfg.role == "executor" && cfg.executor != null;
      executorServiceName = name: "spindle-executor-${name}";
      executorExecStart = name: package:
        pkgs.writeShellScript name ''
          export SPINDLE_MILL_SHARED_SECRET="$(${pkgs.coreutils}/bin/cat "$CREDENTIALS_DIRECTORY/mill-token")"
          exec ${pkgs.coreutils}/bin/env \
            SPINDLE_ROLE=executor \
            SPINDLE_MILL_ARTIFACT_STORE=${cfg.mill.artifactStore} \
            SPINDLE_MILL_DRAIN_TIMEOUT=${toString cfg.mill.drainTimeout}s \
            SPINDLE_MILL_JUMP_LISTEN_ADDR= \
            SPINDLE_MILL_JUMP_HOST_KEY_PATH= \
            ${package}/bin/spindle
        '';

      processEnvironment = instance: [
        "SPINDLE_SERVER_LISTEN_ADDR=${instance.server.listenAddr}"
        "SPINDLE_SERVER_METRICS_LISTEN_ADDR=${instance.server.metricsListenAddr}"
        "SPINDLE_SERVER_DB_PATH=${instance.server.dbPath}"
        "SPINDLE_SERVER_REPO_DIR=${instance.server.repoDir}"
        "SPINDLE_SERVER_HOSTNAME=${instance.server.hostname}"
        "SPINDLE_SERVER_PLC_URL=${instance.server.plcUrl}"
        "SPINDLE_SERVER_LIAR_PDS=${instance.server.liarPds}"
        "SPINDLE_SERVER_FOSTER_KNOT=${instance.server.fosterKnot}"
        "SPINDLE_SERVER_JETSTREAM_ENDPOINT=${instance.server.jetstreamEndpoint}"
        "SPINDLE_SERVER_DEV=${lib.boolToString instance.server.dev}"
        "SPINDLE_SERVER_OWNER=${instance.server.owner}"
        "SPINDLE_SERVER_ADMINS=${concatStringsSep "," instance.server.admins}"
        "SPINDLE_SERVER_ADMISSION=${instance.server.admission}"
        "SPINDLE_SERVER_MAX_JOB_COUNT=${toString instance.server.maxJobCount}"
        "SPINDLE_SERVER_PRIORITY_KNOTS=${concatStringsSep "," instance.server.priorityKnots}"
        "SPINDLE_SERVER_NOTIFY_SLOTS=${toString instance.server.notifySlots}"
        "SPINDLE_SERVER_PRIORITY_NOTIFY_SLOTS=${toString instance.server.priorityNotifySlots}"
        "SPINDLE_SERVER_CORS_ORIGINS=${concatStringsSep "," instance.server.corsOrigins}"
        "SPINDLE_SERVER_SECRETS_PROVIDER=${instance.server.secrets.provider}"
        "SPINDLE_SERVER_SECRETS_OPENBAO_PROXY_ADDR=${instance.server.secrets.openbao.proxyAddr}"
        "SPINDLE_SERVER_SECRETS_OPENBAO_MOUNT=${instance.server.secrets.openbao.mount}"
        "SPINDLE_SERVER_HYDRANT_DIR=${instance.server.hydrant.dir}"
        "SPINDLE_NIXERY_PIPELINES_NIXERY=${instance.pipelines.nixery.nixery}"
        "SPINDLE_NIXERY_PIPELINES_WORKFLOW_TIMEOUT=${instance.pipelines.workflowTimeout}"
        "SPINDLE_NIXERY_PIPELINES_MAX_JOB_MEMORY_MB=${toString instance.pipelines.nixery.maxJobMemoryMb}"
        "SPINDLE_NIXERY_PIPELINES_MAX_CONCURRENT_WORKFLOWS=${toString instance.pipelines.nixery.maxConcurrentWorkflows}"
        "SPINDLE_MICROVM_PIPELINES_IMAGE_DIR=${instance.pipelines.microvm.imageDir}"
        "SPINDLE_MICROVM_PIPELINES_OVERLAY_DIR=${instance.pipelines.microvm.overlayDir}"
        "SPINDLE_MICROVM_PIPELINES_DEFAULT_IMAGE=${instance.pipelines.microvm.defaultImage}"
        "SPINDLE_MICROVM_PIPELINES_AGENT_PORT=${toString instance.pipelines.microvm.agentPort}"
        "SPINDLE_MICROVM_PIPELINES_ENABLE_KVM=${lib.boolToString instance.pipelines.microvm.enableKVM}"
        "SPINDLE_MICROVM_PIPELINES_WORKFLOW_TIMEOUT=${instance.pipelines.workflowTimeout}"
        "SPINDLE_MICROVM_PIPELINES_MAX_TOTAL_MEMORY_MIB=${toString instance.pipelines.microvm.limits.total.memoryMiB}"
        "SPINDLE_MICROVM_PIPELINES_MAX_TOTAL_VCPUS=${toString instance.pipelines.microvm.limits.total.vcpus}"
        "SPINDLE_MICROVM_PIPELINES_MAX_TOTAL_DISK_MIB=${toString instance.pipelines.microvm.limits.total.diskMiB}"
        "SPINDLE_MICROVM_PIPELINES_MAX_WORKFLOW_MEMORY_MIB=${toString instance.pipelines.microvm.limits.workflow.memoryMiB}"
        "SPINDLE_MICROVM_PIPELINES_MAX_WORKFLOW_VCPUS=${toString instance.pipelines.microvm.limits.workflow.vcpus}"
        "SPINDLE_MICROVM_PIPELINES_MAX_WORKFLOW_DISK_MIB=${toString instance.pipelines.microvm.limits.workflow.diskMiB}"
        "SPINDLE_MICROVM_PIPELINES_ENABLE_CGROUPS=${lib.boolToString instance.pipelines.microvm.cgroup.enable}"
        "SPINDLE_MICROVM_PIPELINES_CGROUP_PARENT=${instance.pipelines.microvm.cgroup.parent}"
        "SPINDLE_MICROVM_PIPELINES_CGROUP_PIDS_MAX=${toString instance.pipelines.microvm.cgroup.pidsMax}"
        "SPINDLE_MICROVM_PIPELINES_CGROUP_SWAP_MAX_MIB=${toString instance.pipelines.microvm.cgroup.swapMaxMiB}"
        "SPINDLE_MICROVM_PIPELINES_CGROUP_SUPERVISOR_MEMORY_MIN_MIB=${toString instance.pipelines.microvm.cgroup.supervisorMinMiB}"
        "SPINDLE_MICROVM_PIPELINES_DEBUG_SSH_ENABLED=${lib.boolToString instance.pipelines.microvm.debugSsh.enable}"
        "SPINDLE_MICROVM_PIPELINES_DEBUG_SSH_LISTEN_ADDR=${instance.pipelines.microvm.debugSsh.listenAddr}"
        "SPINDLE_MICROVM_PIPELINES_DEBUG_SSH_HOST=${instance.pipelines.microvm.debugSsh.host}"
        "SPINDLE_MICROVM_PIPELINES_DEBUG_SSH_JUMP_HOST=${instance.pipelines.microvm.debugSsh.jumpHost}"
        "SPINDLE_MICROVM_PIPELINES_DEBUG_SSH_HOST_KEY_PATH=${optionalString (instance.pipelines.microvm.debugSsh.hostKeyPath != null) (toString instance.pipelines.microvm.debugSsh.hostKeyPath)}"
        "SPINDLE_MICROVM_PIPELINES_DEBUG_SSH_GRACE_PERIOD=${instance.pipelines.microvm.debugSsh.gracePeriod}"
        "SPINDLE_NIX_CACHE_READ_URLS=${concatStringsSep "," instance.pipelines.nixCache.readUrls}"
        "SPINDLE_NIX_CACHE_TRUSTED_PUBLIC_KEYS=${concatStringsSep "," instance.pipelines.nixCache.trustedPublicKeys}"
        "SPINDLE_NIX_CACHE_UPLOAD_URL=${instance.pipelines.nixCache.uploadUrl}"
        "SPINDLE_NIX_CACHE_SHARE_PRIVATE_BUILDS=${lib.boolToString instance.pipelines.nixCache.sharePrivateBuilds}"
        "SPINDLE_NIX_CACHE_REQUIRE_SIGNED_UPLOADS=${lib.boolToString instance.pipelines.nixCache.requireSignedUploads}"
        "SPINDLE_NIX_CACHE_ATTIC_URL=${instance.pipelines.nixCache.attic.url}"
        "SPINDLE_QUOTA_USER_CACHE_STORAGE_MIB=${toString instance.quota.user.cacheStorageMiB}"
        "SPINDLE_QUOTA_USER_WORKFLOWS=${toString instance.quota.user.workflows}"
        "SPINDLE_QUOTA_USER_VCPUS=${toString instance.quota.user.vCPUs}"
        "SPINDLE_QUOTA_USER_MEMORY_MIB=${toString instance.quota.user.memoryMiB}"
        "SPINDLE_QUOTA_USER_DISK_MIB=${toString instance.quota.user.diskMiB}"
        "SPINDLE_QUOTA_USER_CI_MINUTES_MONTHLY=${toString instance.quota.user.ciMinutesMonthly}"
        "SPINDLE_QUOTA_USER_WORKFLOW_VCPUS=${toString instance.quota.user.workflowVCPUs}"
        "SPINDLE_QUOTA_USER_WORKFLOW_MEMORY_MIB=${toString instance.quota.user.workflowMemoryMiB}"
        "SPINDLE_QUOTA_USER_WORKFLOW_DISK_MIB=${toString instance.quota.user.workflowDiskMiB}"
        "SPINDLE_QUOTA_REPO_CACHE_STORAGE_MIB=${toString instance.quota.repo.cacheStorageMiB}"
        "SPINDLE_QUOTA_REPO_WORKFLOWS=${toString instance.quota.repo.workflows}"
        "SPINDLE_QUOTA_REPO_VCPUS=${toString instance.quota.repo.vCPUs}"
        "SPINDLE_QUOTA_REPO_MEMORY_MIB=${toString instance.quota.repo.memoryMiB}"
        "SPINDLE_QUOTA_REPO_DISK_MIB=${toString instance.quota.repo.diskMiB}"
        "SPINDLE_QUOTA_REPO_CI_MINUTES_MONTHLY=${toString instance.quota.repo.ciMinutesMonthly}"
        "SPINDLE_QUOTA_REPO_WORKFLOW_VCPUS=${toString instance.quota.repo.workflowVCPUs}"
        "SPINDLE_QUOTA_REPO_WORKFLOW_MEMORY_MIB=${toString instance.quota.repo.workflowMemoryMiB}"
        "SPINDLE_QUOTA_REPO_WORKFLOW_DISK_MIB=${toString instance.quota.repo.workflowDiskMiB}"
        "SPINDLE_ARTIFACT_STORES_DISK_DIR=${instance.artifactStores.disk.dir}"
        "SPINDLE_ARTIFACT_STORES_S3_BUCKET=${instance.artifactStores.s3.bucket}"
        "SPINDLE_ARTIFACT_STORES_S3_REGION=${instance.artifactStores.s3.region}"
        "SPINDLE_MILL_ARTIFACT_STORE=${cfg.mill.artifactStore}"
        "SPINDLE_MILL_DRAIN_TIMEOUT=${toString cfg.mill.drainTimeout}s"
        "SPINDLE_TRACING_ENDPOINT=${instance.tracing.endpoint}"
        "SPINDLE_TRACING_SERVICE_NAME=${instance.tracing.serviceName}"
        "SPINDLE_TRACING_SAMPLE_RATIO=${toString instance.tracing.sampleRatio}"
        "SPINDLE_TRACING_INSECURE=${lib.boolToString instance.tracing.insecure}"
        "SPINDLE_LOG_FORMAT=${instance.logging.format}"
        "SPINDLE_LOGGING_ENDPOINT=${instance.logging.endpoint}"
        "SPINDLE_LOGGING_SERVICE_NAME=${instance.logging.serviceName}"
        "SPINDLE_LOGGING_INSECURE=${lib.boolToString instance.logging.insecure}"
      ];

      # unset options stay out so SPINDLE_CACHE_* set elsewhere still applies
      cacheEnvironment = instance:
        optional (instance.cache.backend != null) "SPINDLE_CACHE_BACKEND=${instance.cache.backend}"
        ++ optional (instance.cache.diskDir != null) "SPINDLE_CACHE_DISK_DIR=${instance.cache.diskDir}"
        ++ optional (instance.cache.storeId != null) "SPINDLE_CACHE_STORE_ID=${instance.cache.storeId}"
        ++ optional (instance.cache.maxBytes != null) "SPINDLE_CACHE_MAX_BYTES=${toString instance.cache.maxBytes}";

      connectionEnvironment = executor: [
        "SPINDLE_MILL_URL=${executor.millUrl}"
        "SPINDLE_MILL_SEATS=${toString executor.seats}"
        "SPINDLE_MILL_LABELS=${concatStringsSep "," executor.labels}"
      ];

      mainEnvironment =
        processEnvironment cfg
        ++ cacheEnvironment cfg
        ++ [
          "SPINDLE_ROLE=${cfg.role}"
          "SPINDLE_MILL_JUMP_LISTEN_ADDR=${cfg.mill.jumpListenAddr}"
          "SPINDLE_MILL_JUMP_HOST_KEY_PATH=${optionalString (cfg.mill.jumpHostKeyPath != null) (toString cfg.mill.jumpHostKeyPath)}"
          "SPINDLE_MILL_DEBUG_EXECUTOR_PORT=${toString cfg.mill.debugExecutorPort}"
          "SPINDLE_MILL_MAX_JUMP_CONNECTIONS=${toString cfg.mill.maxJumpConnections}"
        ]
        ++ optionals (cfg.role != "executor") [
          "SPINDLE_SERVER_KEY_PATH=${toString cfg.keyPath}"
          "SPINDLE_CONTACT_EMAIL=${toString cfg.contact.email}"
          "SPINDLE_LINKS_PRIVACY_POLICY=${optionalString (cfg.links.privacyPolicy != null) cfg.links.privacyPolicy}"
          "SPINDLE_LINKS_TERMS_OF_SERVICE=${optionalString (cfg.links.termsOfService != null) cfg.links.termsOfService}"
        ]
        ++ optionals (cfg.role != "executor" && cfg.pipelines.nixCache.attic.url != "") [
          "SPINDLE_NIX_CACHE_ATTIC_KEY_PATH=${toString cfg.pipelines.nixCache.attic.keyPath}"
          "SPINDLE_NIX_CACHE_MAX_MIB=${toString cfg.pipelines.nixCache.attic.maxMiB}"
          "SPINDLE_NIX_CACHE_RUN_UPLOAD_MIB=${toString cfg.pipelines.nixCache.attic.runUploadMiB}"
          "SPINDLE_NIX_CACHE_RETENTION=${cfg.pipelines.nixCache.attic.retention}"
        ]
        ++ optionals (cfg.role != "executor" && cfg.logsAddr != null) ["SPINDLE_SERVER_LOGS_ADDR=${cfg.logsAddr}"]
        # executors never mint tokens and never run the namespace engine
        ++ optionals (cfg.role != "executor") [
          "SPINDLE_OIDC_ISSUER=${cfg.oidc.issuer}"
          "SPINDLE_OIDC_KEY_PATH=${cfg.oidc.keyPath}"
          "SPINDLE_OIDC_KEY_ID=${cfg.oidc.keyId}"
        ]
        ++ optionals (cfg.role != "executor" && cfg.pipelines.namespace.enable) [
          "SPINDLE_NAMESPACE_PIPELINES_ENABLED=true"
          "SPINDLE_NAMESPACE_PIPELINES_WORKFLOW_TIMEOUT=${cfg.pipelines.namespace.workflowTimeout}"
          "SPINDLE_NAMESPACE_PIPELINES_DEFAULT_MACHINE=${cfg.pipelines.namespace.defaultMachine}"
          "SPINDLE_NAMESPACE_PIPELINES_COMPUTE_ENDPOINT=${cfg.pipelines.namespace.computeEndpoint}"
          "SPINDLE_NAMESPACE_PIPELINES_DEFAULT_IMAGE=${cfg.pipelines.namespace.defaultImage}"
          "SPINDLE_NAMESPACE_PIPELINES_IAM_ENDPOINT=${cfg.pipelines.namespace.iamEndpoint}"
        ]
        ++ optionals isDedicatedExecutor (connectionEnvironment cfg.executor);

      localExecutorEnvironment = executor:
        processEnvironment executor.localService
        ++ cacheEnvironment executor.localService
        ++ [
          "SPINDLE_ROLE=executor"
          "SPINDLE_SERVER_LOG_DIR=/var/log/${executor.localService.stateDirectory}"
        ]
        ++ connectionEnvironment {
          inherit (executor) labels;
          inherit (executor.localService) millUrl seats;
        };

      registrationCommands = concatStringsSep "\n" (mapAttrsToList (
          name: executor: let
            tokenFile = escapeShellArg executor.tokenFile;
            tokenDir = escapeShellArg (builtins.dirOf executor.tokenFile);
            tokenTemplate = escapeShellArg "${executor.tokenFile}.tmp.XXXXXX";
            generateCommand = escapeShellArgs [
              "${cfg.package}/bin/spindle"
              "mill"
              "executor"
              "token"
              "generate"
              "--db"
              (toString cfg.server.dbPath)
            ];
            registerCommand = escapeShellArgs (
              [
                "${cfg.package}/bin/spindle"
                "mill"
                "executor"
                "add"
                "--db"
                (toString cfg.server.dbPath)
                "--token-file"
                executor.tokenFile
              ]
              ++ concatMap (label: ["--label" label]) executor.labels
              ++ [name]
            );
            emptyGeneratedToken = escapeShellArg "generated token for ${name} is empty";
            missingToken = escapeShellArg "token file for ${name} is missing or empty: ${executor.tokenFile}";
          in ''
            ${optionalString (executor.localService != null && executor.localService.generateToken) ''
              if [ ! -e ${tokenFile} ]; then
                if [ ! -d ${tokenDir} ]; then
                  ${pkgs.coreutils}/bin/install -d -m 0700 ${tokenDir}
                fi
                umask 0077
                tmp="$(${pkgs.coreutils}/bin/mktemp ${tokenTemplate})"
                trap '${pkgs.coreutils}/bin/rm -f "$tmp"' EXIT
                ${generateCommand} > "$tmp"
                if [ ! -s "$tmp" ]; then
                  printf '%s\n' ${emptyGeneratedToken} >&2
                  exit 1
                fi
                ${pkgs.coreutils}/bin/chmod 0600 "$tmp"
                ${pkgs.coreutils}/bin/mv "$tmp" ${tokenFile}
                trap - EXIT
              fi
            ''}
            if [ ! -f ${tokenFile} ] || [ ! -s ${tokenFile} ]; then
              printf '%s\n' ${missingToken} >&2
              exit 1
            fi
            ${registerCommand}
          ''
        )
        cfg.mill.executors);

      executorServices =
        mapAttrs' (
          name: executor: let
            service = executor.localService;
          in
            nameValuePair (executorServiceName name) {
              description = "spindle mill executor ${name}";
              after = [
                "network.target"
                "docker.service"
                "spindle.service"
                "spindle-mill-executors.service"
              ];
              requires = [
                "docker.service"
                "spindle-mill-executors.service"
              ];
              partOf = ["spindle.service"];
              wantedBy = ["multi-user.target"];
              path = deps;
              serviceConfig = {
                LogsDirectory = service.stateDirectory;
                StateDirectory = service.stateDirectory;
                Delegate = service.pipelines.microvm.cgroup.enable;
                EnvironmentFile = mkIf (service.environmentFile != null) service.environmentFile;
                Environment = localExecutorEnvironment executor;
                LoadCredential = "mill-token:${executor.tokenFile}";
                ExecStart = executorExecStart (executorServiceName name) service.package;
                TimeoutStopSec = cfg.mill.drainTimeout + 510;
                # the default control-group kill would SIGTERM the guest qemus the drain is waiting on
                KillMode = "mixed";
                Restart = "always";
              };
            }
        )
        localExecutors;
    in
      mkIf cfg.enable {
        assertions =
          mapAttrsToList (name: executor: {
            assertion = !hasPrefix "/nix/store/" executor.tokenFile;
            message = "services.tangled.spindle.mill.executors.${name}.tokenFile must not point into the Nix store";
          })
          cfg.mill.executors
          ++ mapAttrsToList (name: executor: {
            assertion = hasPrefix "/" executor.tokenFile;
            message = "services.tangled.spindle.mill.executors.${name}.tokenFile must be an absolute path";
          })
          cfg.mill.executors
          ++ mapAttrsToList (name: executor: {
            assertion =
              executor.localService
              == null
              || !executor.localService.generateToken
              || (!hasPrefix "/run/" executor.tokenFile && !hasPrefix "/tmp/" executor.tokenFile);
            message = "services.tangled.spindle.mill.executors.${name}.tokenFile must persist when localService.generateToken is enabled";
          })
          cfg.mill.executors
          ++ [
            {
              assertion = cfg.role == "executor" || (cfg.keyPath != null && hasPrefix "/" cfg.keyPath && !hasPrefix "/nix/store/" cfg.keyPath);
              message = "services.tangled.spindle.keyPath must be an absolute path outside the Nix store unless role is executor";
            }
            {
              assertion = cfg.role == "executor" || (cfg.pipelines.nixCache.attic.url == "") == (cfg.pipelines.nixCache.attic.keyPath == null);
              message = "services.tangled.spindle.pipelines.nixCache.attic.url and keyPath must be set together unless role is executor";
            }
            {
              assertion = cfg.pipelines.nixCache.attic.keyPath == null || (hasPrefix "/" cfg.pipelines.nixCache.attic.keyPath && !hasPrefix "/nix/store/" cfg.pipelines.nixCache.attic.keyPath);
              message = "services.tangled.spindle.pipelines.nixCache.attic.keyPath must be an absolute path outside the Nix store";
            }
            {
              assertion = cfg.pipelines.nixCache.attic.url == "" || cfg.pipelines.nixCache.uploadUrl == "";
              message = "services.tangled.spindle.pipelines.nixCache.attic.url and uploadUrl cannot both be set";
            }
            {
              assertion = cfg.role == "executor" || cfg.contact.email != null;
              message = "services.tangled.spindle.contact.email must be set unless role is executor";
            }
            {
              assertion = cfg.allowList == [] || cfg.role != "executor";
              message = "services.tangled.spindle.allowList has no use when role is executor";
            }
            {
              assertion = (cfg.role == "executor") == (cfg.executor != null);
              message = "services.tangled.spindle.executor must be set exactly when role is executor";
            }
            {
              assertion = cfg.mill.executors == {} || cfg.role == "mill";
              message = "services.tangled.spindle.mill.executors requires role mill";
            }
            {
              assertion = !cfg.pipelines.namespace.enable || cfg.role != "executor";
              message = "services.tangled.spindle.pipelines.namespace.enable cannot be set when role is executor";
            }
            {
              assertion = !cfg.pipelines.namespace.enable || (cfg.oidc.issuer != "" && cfg.oidc.keyPath != "");
              message = "services.tangled.spindle.pipelines.namespace.enable requires services.tangled.spindle.oidc.issuer and keyPath";
            }
            {
              assertion = cfg.executor == null || !hasPrefix "/nix/store/" cfg.executor.tokenFile;
              message = "services.tangled.spindle.executor.tokenFile must not point into the Nix store";
            }
            {
              assertion = cfg.executor == null || hasPrefix "/" cfg.executor.tokenFile;
              message = "services.tangled.spindle.executor.tokenFile must be an absolute path";
            }
            {
              assertion = length localAgentPorts == length (unique localAgentPorts);
              message = "services.tangled.spindle.mill.executors must use different localService.pipelines.microvm.agentPort values";
            }
            {
              assertion = all (port: port != cfg.pipelines.microvm.agentPort) localAgentPorts;
              message = "services.tangled.spindle.mill.executors must not use the main spindle's pipelines.microvm.agentPort";
            }
            {
              assertion = length localStateDirectories == length (unique localStateDirectories);
              message = "services.tangled.spindle.mill.executors must use different localService state directories";
            }
            {
              assertion = !elem "spindle" localStateDirectories;
              message = "services.tangled.spindle.mill.executors must not use the main spindle's state directory";
            }
            {
              assertion = length localDbPaths == length (unique localDbPaths);
              message = "services.tangled.spindle.mill.executors must use different localService.server.dbPath values";
            }
            {
              assertion = !elem (toString cfg.server.dbPath) localDbPaths;
              message = "services.tangled.spindle.mill.executors must not use the main spindle's server.dbPath";
            }
            {
              assertion = length localRepoDirs == length (unique localRepoDirs);
              message = "services.tangled.spindle.mill.executors must use different localService.server.repoDir values";
            }
            {
              assertion = !elem (toString cfg.server.repoDir) localRepoDirs;
              message = "services.tangled.spindle.mill.executors must not use the main spindle's server.repoDir";
            }
            {
              assertion = length localDebugSshListenAddrs == length (unique localDebugSshListenAddrs);
              message = "services.tangled.spindle.mill.executors must use different localService.pipelines.microvm.debugSsh.listenAddr values";
            }
            {
              assertion = length localMetricsListenAddrs == length (unique localMetricsListenAddrs);
              message = "services.tangled.spindle.mill.executors must use different localService.server.metricsListenAddr values";
            }
            {
              assertion = !elem cfg.server.metricsListenAddr localMetricsListenAddrs;
              message = "services.tangled.spindle.mill.executors must not use the main spindle's server.metricsListenAddr";
            }
            {
              assertion =
                if cfg.mill.artifactStore == "disk"
                then all (service: toString service.artifactStores.disk.dir == toString cfg.artifactStores.disk.dir) (attrValues localServices)
                else
                  all (
                    service:
                      service.artifactStores.s3.bucket
                      == cfg.artifactStores.s3.bucket
                      && service.artifactStores.s3.region == cfg.artifactStores.s3.region
                  )
                  (attrValues localServices);
              message = "services.tangled.spindle.mill.executors must use the main spindle's configured artifact store";
            }
            {
              assertion =
                cfg.cache.backend
                != "disk"
                || cfg.cache.storeId == null
                || all (service: service.cache.storeId != cfg.cache.storeId || (cfg.cache.diskDir != null && service.cache.diskDir == cfg.cache.diskDir)) (attrValues localServices);
              message = "services.tangled.spindle.mill.executors sharing the main spindle's disk cache.storeId must use its cache.diskDir, set explicitly";
            }
          ];

        services.tangled.spindle.server = mkIf isDedicatedExecutor {
          listenAddr = mkDefault "127.0.0.1:0";
          hostname = mkForce cfg.executor.name;
          owner = mkForce "";
        };

        environment.systemPackages = [
          (pkgs.writeShellScriptBin "spindle" ''
            export PATH="${lib.makeBinPath deps}:$PATH"
            ${lib.optionalString (cfg.environmentFile != null) "set -a; source ${cfg.environmentFile}; set +a"}
            ${lib.concatMapStringsSep "\n" (entry: "export ${entry}") mainEnvironment}
            ${lib.optionalString isDedicatedExecutor "export SPINDLE_MILL_SHARED_SECRET=\"$(${pkgs.coreutils}/bin/cat ${escapeShellArg cfg.executor.tokenFile})\""}
            exec ${cfg.package}/bin/spindle "$@"
          '')
        ];

        virtualisation.docker.enable = true;

        boot.kernelModules = ["vhost" "vsock" "vhost_vsock"];

        systemd.services =
          {
            spindle-mill-executors = mkIf hasRegistrations {
              description = "register spindle mill executors";
              before =
                ["spindle.service"]
                ++ mapAttrsToList (name: _: "${executorServiceName name}.service") localExecutors;
              wantedBy = ["multi-user.target"];
              serviceConfig = {
                Type = "oneshot";
                RemainAfterExit = true;
                StateDirectory = "spindle";
              };
              script = registrationCommands;
            };

            spindle = {
              description = "spindle service";
              after =
                [
                  "network.target"
                  "docker.service"
                ]
                ++ optional hasRegistrations "spindle-mill-executors.service";
              requires = optional hasRegistrations "spindle-mill-executors.service";
              wantedBy = ["multi-user.target"];
              path = deps;
              serviceConfig = {
                LogsDirectory = "spindle";
                StateDirectory = "spindle";
                Delegate = cfg.pipelines.microvm.cgroup.enable;
                EnvironmentFile = mkIf (cfg.environmentFile != null) cfg.environmentFile;
                Environment = mainEnvironment;
                LoadCredential = mkIf isDedicatedExecutor "mill-token:${cfg.executor.tokenFile}";
                ExecStartPre = map (did: "${cfg.package}/bin/spindle allowlist add ${did}") cfg.allowList;
                ExecStart =
                  if isDedicatedExecutor
                  then executorExecStart "spindle-executor" cfg.package
                  else "${pkgs.coreutils}/bin/env SPINDLE_ROLE=${cfg.role} SPINDLE_MILL_ARTIFACT_STORE=${cfg.mill.artifactStore} SPINDLE_MILL_DRAIN_TIMEOUT=${toString cfg.mill.drainTimeout}s ${cfg.package}/bin/spindle";
                TimeoutStopSec = cfg.mill.drainTimeout + 510;
                KillMode = mkIf isDedicatedExecutor "mixed";
                Restart = "always";
                RestartMode = mkIf (localExecutors != {}) "direct";
              };
            };
          }
          // executorServices;
      };
  }
