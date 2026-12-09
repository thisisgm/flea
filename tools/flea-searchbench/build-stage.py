"""Patch only a fresh marked archive of the exact candidate, then build it."""
import argparse
import io
import json
import os
from pathlib import Path
import subprocess
import tarfile

from artifacts import digest, resolve_candidate

HERE = Path(__file__).resolve().parent


def extract_source(data, destination):
    with tarfile.open(fileobj=io.BytesIO(data)) as stream:
        members = [member for member in stream.getmembers() if member.isfile() or member.isdir()]
        stream.extractall(destination, members=members, filter='data')


def build(repo, root, candidate_rev="HEAD"):
    if not root.is_absolute() or root != root.resolve() or not (root / '.findbench-root').is_file():
        raise ValueError('absolute marked build root required')
    commit = resolve_candidate(repo, candidate_rev)
    source = root / 'candidate'
    source.mkdir()
    archive = subprocess.run(['git', '-C', str(repo), 'archive', commit], check=True, capture_output=True).stdout
    extract_source(archive, source)
    patch = HERE / 'engine/flea-metrics.patch'
    instrument(source, commit)
    target = root / 'candidate-target'
    subprocess.run(['cargo', 'build', '--locked', '--offline', '--release', '--bin', 'flea',
                    '--target-dir', str(target)], cwd=source, check=True)
    binary = target / 'release/flea'
    identity = dict(commit=commit, binary=str(binary), sha256=digest(binary),
                    metrics_patch_sha256=digest(patch), stage_sha256=digest(HERE / 'stage.rs'))
    (root / 'candidate.json').write_text(json.dumps(identity, indent=2) + '\n')
    return identity


def instrument(source, commit):
    patch = HERE / 'engine/flea-metrics.patch'
    env = dict(os.environ, GIT_CEILING_DIRECTORIES=str(source.parent))
    subprocess.run(['git', 'apply', str(patch)], cwd=source, env=env, check=True)
    (source / 'src/backend/stagebench.rs').write_text((HERE / 'stage.rs').read_text().replace('@CANDIDATE_COMMIT@', commit[:12]))
    mod = source / 'src/backend/mod.rs'
    mod.write_text(mod.read_text() + '\npub(crate) mod stagebench;\n')
    main = source / 'src/main.rs'
    walk = source / 'src/backend/searchwalk.rs'
    entry = '    if args.get(1).map(String::as_str) == Some("--plugin-host") {'
    walk_test = '#[cfg(test)]\npub(crate) fn walk('
    stage = """    if args.get(1).map(String::as_str) == Some("--search-stage") {
        if let Err(error) = backend::stagebench::main(&args) {
            eprintln!("{error}");
            std::process::exit(2);
        }
        return;
    }

"""
    for path, anchor, replacement in [(main, entry, stage + entry), (walk, walk_test, 'pub(crate) fn walk(')]:
        text = path.read_text()
        if text.count(anchor) != 1:
            raise ValueError(f'stage instrumentation anchor differs in {path}')
        path.write_text(text.replace(anchor, replacement))



if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('root', type=Path)
    parser.add_argument('--repo', type=Path, default=HERE.parents[1])
    parser.add_argument('--candidate-rev', default='HEAD')
    args = parser.parse_args()
    print(json.dumps(build(args.repo, args.root, args.candidate_rev)))
