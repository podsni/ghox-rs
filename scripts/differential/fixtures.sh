# sourced inside $HOME/repo with HOME set
fx_cfg() {
  mkdir -p $HOME/.config/ghox $HOME/.ssh
  ssh-keygen -q -t ed25519 -N '' -C work -f $HOME/.ssh/id_work >/dev/null
  chmod 644 $HOME/.ssh/id_work
  cat > $HOME/.config/ghox/config.json <<EOF
{
  "accounts": [
    {"name":"work","gitUserName":"Work User","gitEmail":"work@corp.com","ssh":{"keyPath":"~/.ssh/id_work","hostAlias":"github-work"},"token":{"username":"workuser","token":"tok123"}},
    {"name":"Personal","gitUserName":"Me","gitEmail":"me@home.com","token":{"username":"meuser","token":"tok456"}},
    {"name":"lab","gitEmail":"lab@x.org","platform":{"type":"gitlab","domain":"127.0.0.1:1"},"token":{"username":"labu","token":"t"},"ssh":{"keyPath":"~/.ssh/missing_key"}}
  ],
  "activityLog": [
    {"timestamp":"2026-01-02T03:04:05Z","action":"switch","accountName":"work","repoPath":"/r","method":"ssh","success":true},
    {"timestamp":"garbage","action":"add","accountName":"x","success":false}
  ]
}
EOF
}
fx_repo() {
  git init -q -b main . && git config user.name "Work User" && git config user.email work@corp.com
  git remote add origin "${1:-git@github.com:acme/app.git}"
  git commit -q --allow-empty -m init
}
