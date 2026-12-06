# thanos

*"Perfectly balanced, as all disks should be."*

Deletes `node_modules`, Rust `target/`, and `.next` in git checkouts you haven't touched for 3 days, plus outdated `next-darwin` packages in `~/Library/Caches/next-swc`. macOS, runs daily via launchd.

## Install

```sh
brew install anubhavitis/thanos/thanos
```

## Use

```sh
thanos add repo ~/code/my-app   # or: thanos add dir ~/code
thanos setup                    # turn on daily jobs + permissions
thanos check                    # see what's stale; d to snap
```

Uninstall: `thanos uninstall`.

**Docs:** [thanos.anubhav.wtf/docs](https://thanos.anubhav.wtf/docs)
