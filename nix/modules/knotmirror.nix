{
  config,
  pkgs,
  lib,
  ...
}: let
  cfg = config.services.tangled.knotmirror;
in
  with lib; {
    options.services.tangled.knotmirror = {
      enable = mkOption {
        type = types.bool;
        default = false;
        description = "Enable a tangled knotmirror";
      };

      package = mkOption {
        type = types.package;
        description = "Package to use for the knotmirror";
      };

      listenAddr = mkOption {
        type = types.str;
        default = "127.0.0.1:9001";
        description = "Address to listen on";
      };

      hostname = mkOption {
        type = types.str;
        example = "my.knotmirror.com";
        description = "Hostname for the server (required)";
      };

      dbUrl = mkOption {
        type = types.str;
        example = "postgresql://...";
        description = "Database URL. postgresql expected (required)";
      };

      hydrantUrl = mkOption {
        type = types.str;
        example = "http://127.0.0.1:3000";
        description = "Base URL of the hydrant whose /stream feeds knotmirror. It must include org.tangled.* in its collections and org.tangled.git.refs in its signals";
      };

      logging = {
        endpoint = mkOption {
          type = types.str;
          default = "";
          description = "Full OTLP/HTTP logs endpoint, e.g. http://prometheus:3100/otlp/v1/logs (empty disables export)";
        };

        serviceName = mkOption {
          type = types.str;
          default = "gitmirror";
          description = "OpenTelemetry log service name";
        };
      };

      atpPlcUrl = mkOption {
        type = types.str;
        default = "https://plc.directory";
        description = "atproto PLC directory";
      };

      deliberiUrl = mkOption {
        type = types.str;
        default = "";
        description = "base URL of deliberi, asked for an actor's verified emails when counting their commits";
      };

      deliberiDid = mkOption {
        type = types.str;
        default = "";
        description = "deliberi's service DID, the audience of the service auth sent to it";
      };

      environmentFile = mkOption {
        type = types.nullOr types.path;
        default = null;
        description = "file with secret env vars such as KNOTMIRROR_SERVICE_PRIVATE_KEY";
      };
    };
    config = mkIf cfg.enable {
      assertions = [
        {
          assertion = (cfg.deliberiUrl == "") == (cfg.deliberiDid == "");
          message = "services.tangled.knotmirror deliberiUrl and deliberiDid must be set together";
        }
        {
          assertion = cfg.deliberiUrl == "" || cfg.environmentFile != null;
          message = "services.tangled.knotmirror environmentFile is required when deliberi is configured";
        }
      ];

      environment.systemPackages = [
        pkgs.git
        cfg.package
      ];

      systemd.services.knotmirror = {
        description = "knotmirror service";
        after = ["network.target"];
        wantedBy = ["multi-user.target"];
        serviceConfig = {
          LogsDirectory = "knotmirror";
          StateDirectory = "knotmirror";
          EnvironmentFile = mkIf (cfg.environmentFile != null) cfg.environmentFile;
          Environment =
            [
              "KNOTMIRROR_BIND=${cfg.listenAddr}"
              "KNOTMIRROR_DATABASE_URL=${cfg.dbUrl}"
              "KNOTMIRROR_HYDRANT_URL=${cfg.hydrantUrl}"
              "KNOTMIRROR_SCAN_PATH=/var/lib/knotmirror/repos"
              "KNOTMIRROR_PLC_URL=${cfg.atpPlcUrl}"
              "KNOTMIRROR_SERVICE_DID=did:web:${cfg.hostname}"
              "KNOTMIRROR_LOG_ENDPOINT=${cfg.logging.endpoint}"
              "KNOTMIRROR_LOG_SERVICE_NAME=${cfg.logging.serviceName}"
            ]
            ++ optionals (cfg.deliberiUrl != "") [
              "KNOTMIRROR_DELIBERI_URL=${cfg.deliberiUrl}"
              "KNOTMIRROR_DELIBERI_DID=${cfg.deliberiDid}"
            ];
          ExecStart = "${getExe cfg.package} serve";
          Restart = "always";
        };
      };
    };
  }
