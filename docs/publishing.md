# Publish a theme

You made a theme and want others to have it. There are four ways. They are equal:
Glint treats a theme the same wherever it came from. None needs an account with
Glint, a review or a fee, and there is no marketplace.

| Way | You need | Others run |
|---|---|---|
| [A file](#a-file) | a place to put it, or a mail | `glint theme import ./quicksilver.glint` |
| [A Git repository](#a-git-repository) | a public Git server | `glint theme install https://example.com/quicksilver.git` |
| [Your own registry](#your-own-registry) | a repository on GitHub or GitLab.com | `glint registry add mine https://github.com/you/themes.git` |
| [Glint's library](#glints-library) | a pull request | `glint theme install official/quicksilver` |

The commands are *proposed* until the first release, like Glint itself. No version
shows a theme on the desktop yet, so say so to those who try yours.

## Before you publish

```sh
glint theme build
glint theme validate --strict
glint theme pack
```

- `build` is for themes with a `src/` folder and needs Node.js. A theme of
  finished pages has nothing to build.
- `validate --strict` finds what others would trip over: missing files, addresses
  on the network, text that is hard to read, buttons without a name.
- `pack` writes one `.glint` and prints its SHA-256. The same files give the same
  file, byte for byte.

In `glint.json`, choose an `id` that belongs to you, such as
`dev.yourname.quicksilver`, and leave `official.` to Glint. Raise `version` with every
change, name a `license`, and list under `platforms` only systems for which you
have a plan. Write into your README what you tried and what you did not.

Everything in the package must be yours to give away: fonts, icons and pictures
too. The licence of your theme is your decision.

## A file

Put the `.glint` anywhere: a web page, a release page, a mail. Publish the
SHA-256 beside it, so that a link can be checked:

```sh
glint theme install --sha256 6d3a5bdc9e0b0dbf5ad4f1ed8cd66c3d4f5a7e4c2b7e6ff2a93a1be1a2c0d9ef https://example.com/quicksilver.glint
```

This works without Git, without a server of your own, and offline with
`glint theme import`.

## A Git repository

Put the theme at the root of a repository, `glint.json` first. Glint builds
nothing at the other end, so **commit `dist/`** if your theme has a build. Then
tag it:

```sh
git tag v1.0.0
git push --tags
```

Others install a tag, a branch, or a directory of a larger repository:

```sh
glint theme install https://example.com/quicksilver.git#v1.0.0
glint theme install https://example.com/themes.git#main:quicksilver
```

Glint records the commit. When you move a branch, nobody's theme changes until
they ask for it. Submodules, symbolic links and Git LFS files are refused
([details](architecture/git-sources.md)).

## Your own registry

A registry is a repository with a list of themes, `registry.json`. Whoever adds
it finds your themes with `glint theme browse` and `glint theme search`.

```json
{
  "schemaVersion": 1,
  "registryId": "yourname",
  "name": "Themes by yourname",
  "packages": [
    {
      "id": "dev.yourname.quicksilver",
      "kind": "theme",
      "name": "Quicksilver",
      "version": "1.0.0",
      "path": "themes/quicksilver-1.0.0.glint",
      "preview": "previews/quicksilver.png",
      "platforms": ["windows", "linux"],
      "integrity": "sha256:6d3a5bdc9e0b0dbf5ad4f1ed8cd66c3d4f5a7e4c2b7e6ff2a93a1be1a2c0d9ef"
    }
  ]
}
```

`path` is the `.glint` in the same repository, or a theme's directory there.
`preview` is a picture of the theme in the same repository; people see it before
they download anything. `integrity` is the SHA-256 that `glint theme pack` printed.
Every field is required
([schema](https://github.com/Astraive/glint-library/blob/128d0a5/schemas/registry-v1.schema.json)).
Try it before you announce it:

```sh
glint registry add mine https://github.com/you/themes.git
glint registry sync mine
glint theme install mine/quicksilver
```

Registries work on GitHub and GitLab.com
([details](architecture/registries.md)).

## Glint's library

[glint-library](https://github.com/Astraive/glint-library) is Glint's own
registry, and every Glint knows it. Submitting is optional and changes nothing
about your theme. Its
[contributing guide](https://github.com/Astraive/glint-library/blob/main/CONTRIBUTING.md)
has the rules. It does not take themes yet.

## A new version

Raise `version`, pack, and publish it the same way. `glint theme update --check`
tells people about it when they installed from a link, Git or a registry, and
shows them which permissions it adds. Nothing is updated behind their back.

## How this is checked

`cargo test -p glint-cli --test cli_registry` installs a theme from a link, a Git
repository and a registry on a server on the same computer, without an account.
`cargo test -p glint-cli --test examples_roundtrip -- --ignored` hands
the [examples](../examples/README.md) over as files, without a network.
