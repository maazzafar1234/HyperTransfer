# Git workflow

The stable integration branch is `main`. Every module uses its own branch, e.g. `module/02-ui-native-bridge`. Start work on the module branch before editing, commit tested changes on that branch, push, then review and merge it into main. Retain module branches for the project's history.

## First module

The initial foundation commit belongs to `module/01-foundation`. For an empty remote, the initial main branch can point to the same tested commit, and both branches can be pushed.

```powershell
git remote add origin https://github.com/YOUR_USERNAME/YOUR_REPOSITORY.git
git push -u origin main
git switch module/01-foundation
git push -u origin module/01-foundation
```

If the remote already has commits, fetch and inspect its history first. Do not force-push or overwrite existing work. If you are not signed in, authenticate using Git Credential Manager or GitHub CLI; never share access tokens in chat or store them in source files.

## Later modules

```powershell
git switch main
git pull --ff-only origin main
git switch -c module/02-ui-native-bridge

# Implement and test module 02.
git add .
git commit -m "feat(bridge): connect approved UI with Tauri native commands"
git push -u origin module/02-ui-native-bridge
```

Open a pull request from the module branch to main, review/test, then merge. Start the next dependent module from updated main. Do not delete the module branches if you wish to retain them.
