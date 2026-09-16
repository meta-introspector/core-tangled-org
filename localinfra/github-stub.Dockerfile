FROM python:3.12-alpine

RUN apk add --no-cache git

WORKDIR /app
COPY localinfra/github-stub /app/github-stub

ENV PORT=8000 \
    GITHUB_CLIENT_ID=ghstub-client-id \
    GITHUB_CLIENT_SECRET=ghstub-client-secret \
    GITHUB_APP_SLUG=tangled-dev-stub \
    REPOS_DIR=/data/repos \
    PYTHONUNBUFFERED=1

EXPOSE 8000

CMD ["python3", "/app/github-stub/server.py"]
