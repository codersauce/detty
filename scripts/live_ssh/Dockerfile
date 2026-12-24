FROM debian:stable-slim
RUN apt-get update -qq \
    && apt-get install -qq -y openssh-server procps python3 \
    && mkdir -p /run/sshd ~/.ssh \
    && ssh-keygen -q -t ed25519 -N '' -f ~/.ssh/id_ed25519 \
    && cp ~/.ssh/id_ed25519.pub ~/.ssh/authorized_keys \
    && printf 'Host *\n StrictHostKeyChecking no\n LogLevel ERROR\n' > ~/.ssh/config
