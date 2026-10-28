{
  config,
  pkgs,
  lib,
  ...
}: let
  cfg = config.services.tangled.sitesd;

  serve = pkgs.writeShellScript "sitesd-serve" ''
    set -eu
    SITESD_PRIVATE_KEY="$(cat "$CREDENTIALS_DIRECTORY/private-key")"
    CLOUDFLARE_R2_ACCESS_KEY_ID="$(cat "$CREDENTIALS_DIRECTORY/r2-access-key-id")"
    CLOUDFLARE_R2_SECRET_ACCESS_KEY="$(cat "$CREDENTIALS_DIRECTORY/r2-secret-access-key")"
    export SITESD_PRIVATE_KEY CLOUDFLARE_R2_ACCESS_KEY_ID CLOUDFLARE_R2_SECRET_ACCESS_KEY
    exec ${lib.getExe cfg.package}
  '';
in
  with lib; {
    options.services.tangled.sitesd = {
      enable = mkEnableOption "tangled static site deploy service";

      package = mkOption {
        type = types.package;
        description = "sitesd package to run";
      };

      listenAddr = mkOption {
        type = types.str;
        default = "127.0.0.1:8080";
        description = "address of the public listener, which serves the did document and /healthz";
      };

      internalAddr = mkOption {
        type = types.str;
        default = "127.0.0.1:8081";
        description = ''
          address of the listener that takes the sites worker's unauthenticated POST /deploy,
          so keep it private
        '';
      };

      workerUrl = mkOption {
        type = types.str;
        description = "origin of the sites worker, which sitesd reports deploys to";
      };

      audience = mkOption {
        type = types.str;
        description = "did the worker expects as the audience of sitesd's service auth";
      };

      issuer = mkOption {
        type = types.str;
        description = "did sitesd signs service auth as, and the worker's SITES_SD_DID";
      };

      knots = mkOption {
        type = types.listOf types.str;
        default = [];
        description = "knots whose repos may deploy. empty lets every knot deploy";
      };

      jetstreamEndpoint = mkOption {
        type = types.str;
        description = "jetstream that carries the knots' org.tangled.git.refs, like hydrant's /subscribe";
      };

      redisAddr = mkOption {
        type = types.str;
        default = "127.0.0.1:6379";
        description = "redis that keeps the jetstream cursor, so a restart doesn't skip pushes";
      };

      cloudflareAccountId = mkOption {
        type = types.str;
        description = "account of the R2 bucket";
      };

      r2Bucket = mkOption {
        type = types.str;
        description = "R2 bucket the sites worker serves from";
      };

      privateKeyFile = mkOption {
        type = types.path;
        description = "file holding SITESD_PRIVATE_KEY, the P-256 signing key as 64 hex chars";
      };

      r2AccessKeyIdFile = mkOption {
        type = types.path;
        description = "file holding the R2 S3 access key id";
      };

      r2SecretAccessKeyFile = mkOption {
        type = types.path;
        description = "file holding the R2 S3 secret access key";
      };
    };

    config = mkIf cfg.enable {
      systemd.services.sitesd = {
        description = "tangled static site deploy service";
        after = ["network-online.target"];
        wants = ["network-online.target"];
        wantedBy = ["multi-user.target"];
        serviceConfig = {
          Environment = [
            "SITESD_LISTEN=${cfg.listenAddr}"
            "SITESD_INTERNAL_ADDR=${cfg.internalAddr}"
            "SITESD_WORKER_URL=${cfg.workerUrl}"
            "SITESD_AUDIENCE=${cfg.audience}"
            "SITESD_ISSUER=${cfg.issuer}"
            "SITESD_KNOTS=${concatStringsSep "," cfg.knots}"
            "SITESD_JETSTREAM_ENDPOINT=${cfg.jetstreamEndpoint}"
            "SITESD_REDIS=${cfg.redisAddr}"
            "CLOUDFLARE_ACCOUNT_ID=${cfg.cloudflareAccountId}"
            "CLOUDFLARE_R2_BUCKET=${cfg.r2Bucket}"
          ];
          LoadCredential = [
            "private-key:${cfg.privateKeyFile}"
            "r2-access-key-id:${cfg.r2AccessKeyIdFile}"
            "r2-secret-access-key:${cfg.r2SecretAccessKeyFile}"
          ];
          ExecStart = "${serve}";
          Restart = "always";
          DynamicUser = true;
        };
      };
    };
  }
