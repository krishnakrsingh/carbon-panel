# Agent exec-sandbox image for Carbon MCP `run_command` / `start_job`.
# Built locally by packaging/install.sh (tag: carbon-exec-sandbox:latest).
# Contains the basics a coding agent expects so commands inside the sandbox
# can actually install, build, test and run typical projects offline.
FROM ubuntu:24.04

ENV DEBIAN_FRONTEND=noninteractive \
    LANG=C.UTF-8 \
    LC_ALL=C.UTF-8

RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      bash ca-certificates curl wget git openssh-client \
      build-essential pkg-config make cmake \
      python3 python3-pip python3-venv \
      nodejs npm \
      jq ripgrep fd-find unzip zip xz-utils \
      sqlite3 procps less vim-tiny \
 && rm -rf /var/lib/apt/lists/*

# Home for non-root sandbox users; /tmp is a tmpfs at runtime.
RUN mkdir -p /home/sandbox && chmod 0777 /home/sandbox
ENV HOME=/home/sandbox
WORKDIR /home/sandbox
