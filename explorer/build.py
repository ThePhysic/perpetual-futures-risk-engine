"""Build the static explorer from replayed simulator fixtures and recorded reports."""

import argparse
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile


EXPLORER = Path(__file__).resolve().parent
ROOT = EXPLORER.parent
STATIC = ('index.html', 'style.css', 'app.js')
SOCIAL_PREVIEW = 'docs/media/social-preview.png'
HISTORICAL_REPORT = 'research/results/historical-replay.md'
NATIVE_REPORT = 'platform/reports/performance.md'
BENCHMARK_BASELINE = 'platform/reports/risk-benchmark-baseline.json'
BENCHMARK_OPTIMIZED = 'platform/reports/risk-benchmark.json'
BENCHMARK_RELEASE = 'platform/reports/risk-benchmark-release.json'
STRESS_REPORT = 'platform/reports/margin-modes-operator.md'
STRESS_SUMMARY = 'platform/reports/stress.json'
MARGIN_REPORT = 'platform/reports/margin-modes.md'
SOLANA_RECORD = 'blockchain/evidence/local-validator.json'
SOLANA_REPORT = 'blockchain/README.md'
EVALUATION = 'research/results/evaluation.json'
RESEARCH_REPORT = 'research/results/REPORT.md'
MARKETS = 'research/results/markets.json'
JS_MAX_SAFE_INTEGER = 2**53 - 1


def read_json(path):
    return json.loads(path.read_text(encoding='utf-8'))


def take(record, *keys):
    return {key: record[key] for key in keys}


def run(*args, data=None):
    return subprocess.run(args, cwd=ROOT, input=data, text=True, encoding='utf-8',
                          check=True, stdout=subprocess.PIPE).stdout


def exact_in_browser(value):
    """Keep large policy bounds and balances exact when JSON is decoded by JavaScript."""
    if type(value) is int and abs(value) > JS_MAX_SAFE_INTEGER:
        return str(value)
    if isinstance(value, dict):
        return {key: exact_in_browser(item) for key, item in value.items()}
    if isinstance(value, list):
        return [exact_in_browser(item) for item in value]
    return value


def flagship_timeline(binary, directory, summary):
    recorded = directory / summary['policy']
    requests, receipts, ledger, before, final = (
        read_json(recorded / (name + '.json'))
        for name in ('input', 'receipts', 'ledger', 'before', 'final')
    )
    db = directory / (summary['policy'] + '-timeline.sqlite')
    steps = []
    for request, expected in zip(requests, receipts, strict=True):
        receipt = json.loads(run(binary, 'run', db, data=json.dumps(request) + '\n'))
        snapshot = json.loads(run(binary, 'inspect', db))
        if receipt != expected or snapshot['sequence'] != request['id'] or snapshot['revision'] != receipt['after']:
            raise ValueError(f"native projection diverged at {summary['policy']} request {request['id']}")
        events = ledger[receipt['before']:receipt['after']]
        postings = [dict(posting, revision=event['revision'], operation=next(iter(event['command'])))
                    for event in events for posting in event['postings']]
        steps.append({'request': request, 'receipt': receipt, 'snapshot': snapshot,
                      'events': events, 'postings': postings})

    fresh_ledger = [json.loads(line) for line in run(binary, 'ledger', db).splitlines()]
    if (steps[before['sequence'] - 1]['snapshot'] != before or steps[-1]['snapshot'] != final
            or fresh_ledger != ledger):
        raise ValueError(f"timeline disagrees with the recorded {summary['policy']} replay")
    run(binary, 'verify', db)
    return {'policy': summary['policy'], 'summary': summary, 'beforeShock': before['sequence'], 'steps': steps}


def recorded_fixtures(binary, directory):
    stress_dir = directory / 'stress'
    stress = json.loads(run(sys.executable, 'platform/examples/stress.py', binary, stress_dir))
    if (stress != read_json(ROOT / STRESS_SUMMARY)
            or run(sys.executable, 'platform/report.py', stress_dir) != (ROOT / STRESS_REPORT).read_text(encoding='utf-8')):
        raise ValueError('flagship replay no longer matches the recorded evidence')
    modes_script = 'platform/examples/margin_modes.py'
    if run(sys.executable, modes_script, binary) != (ROOT / MARGIN_REPORT).read_text(encoding='utf-8'):
        raise ValueError('margin mode replay no longer matches the recorded evidence')
    margin_modes = json.loads(run(sys.executable, modes_script, binary, '--json'))
    return [flagship_timeline(binary, stress_dir, row) for row in stress], margin_modes


def historical_replay():
    section = (ROOT / HISTORICAL_REPORT).read_text(encoding='utf-8').strip().split('\n\n')
    columns = ('date', 'received', 'mark', 'equity', 'initial', 'maintenance', 'headroom')
    header, separator, *table = section[2].splitlines()
    if not header.startswith('| Price date | Assumed receipt (UTC) |') or not separator.startswith('|---'):
        raise ValueError('historical replay table header changed')
    observations = []
    for line in table:
        values = [cell.strip().replace(',', '') for cell in line.strip('|').split('|')]
        if not re.fullmatch(r'\d{4}-\d{2}-\d{2}', values[0]):
            raise ValueError('unexpected historical replay observation')
        observations.append(dict(zip(columns, values, strict=True)))
    totals = re.fullmatch(
        r'The ledger charged USD (?P<trading_fees>\d+\.\d{6}) in trading fees and '
        r'USD (?P<liquidation_fees>\d+\.\d{6}) in liquidation fees to the trader\. '
        r'Insurance paid USD (?P<insurance>\d+\.\d{6}), including its seed and the liquidation fee\. '
        r'The final uncovered loss is USD (?P<uncovered>\d+\.\d{6})\.', section[4])
    if totals is None:
        raise ValueError('historical replay financial totals changed format')
    return {'observations': observations, 'narrative': [section[i] for i in (1, 3, 4, 5)],
            'totals': totals.groupdict(),
            'source': HISTORICAL_REPORT}


def empirical_results():
    evaluation = read_json(ROOT / EVALUATION)
    markets = read_json(ROOT / MARKETS)
    return {**take(evaluation, 'cutoff', 'test_end', 'dataset_version', 'heldout'),
            'markets': {asset: take(profile, 'status', 'effective_utc', 'units_per_lot', 'policy')
                        for asset, profile in markets.items()}, 'source': RESEARCH_REPORT,
            'measurements_source': EVALUATION}


def native_measurements():
    rows = []
    for label, revision, source in [('Archived before price-commit optimization', 'bd3f747', BENCHMARK_BASELINE),
                                    ('Archived after price-commit optimization', '10683cc', BENCHMARK_OPTIMIZED)]:
        rows.append({'label': label, 'revision': revision, 'source': source,
                     **take(read_json(ROOT / source), 'portfolio_workloads', 'matching_workload', 'warmup_iterations')})
    release = read_json(ROOT / BENCHMARK_RELEASE)
    for key, label in [('baseline', 'Before correctness changes, paired benchmark'),
                       ('candidate', 'Release engine, paired benchmark')]:
        rows.append({'label': label, 'revision': release['binaries'][key]['revision'], 'source': BENCHMARK_RELEASE,
                     'repetitions': release['measured_repetitions_per_binary'],
                     **take(release['median'][key], 'portfolio_workloads', 'matching_workload')})
    return {'source': NATIVE_REPORT, 'measurements': rows}


def local_validator():
    artifact = read_json(ROOT / SOLANA_RECORD)
    recovery = artifact['recovery']['reconciliation']
    transactions = [take(transaction, 'operation', 'signature', 'slot', 'error', 'transaction_fee_lamports',
                         'compute_units', 'message_accounts', 'resolved_after_timeout')
                    for transaction in artifact['transactions']]
    return {**take(artifact, 'validator', 'shared_vectors', 'market_account_bytes', 'trader_account_bytes',
                   'vault_amount_atoms', 'withdrawn_atoms', 'sbf_sha256'),
            'transactions': transactions, 'recovery': take(recovery, 'from_slot', 'to_slot'),
            'source': SOLANA_RECORD, 'methodology': SOLANA_REPORT}


def build(binary, output, evidence_only=False):
    # Reject foreign files before copying to a publishable directory. Only these static files and the
    # evidence projection are deployable. Market datasets and local validator ledgers stay in place.
    expected = {'evidence.json'} if evidence_only else {'evidence.json', '.nojekyll', 'social-preview.png', *STATIC}
    output.mkdir(parents=True, exist_ok=True)
    for entry in output.iterdir():
        if entry.name not in expected or not entry.is_file() or entry.is_symlink():
            raise ValueError('build output must be a dedicated directory: unexpected ' + entry.name)

    with tempfile.TemporaryDirectory(prefix='perp-explorer-') as directory:
        flagship, margin_modes = recorded_fixtures(binary, Path(directory))
    evidence = exact_in_browser({'schema': 1, 'flagship': flagship, 'marginModes': margin_modes,
                                 'historical': historical_replay(), 'empirical': empirical_results(),
                                 'native': native_measurements(), 'solana': local_validator(),
                                 'sources': {'flagship': STRESS_REPORT, 'marginModes': MARGIN_REPORT}})
    (output / 'evidence.json').write_text(json.dumps(evidence, ensure_ascii=False, allow_nan=False,
                                                    separators=(',', ':'), sort_keys=True) + '\n', encoding='utf-8',
                                          newline='\n')
    if not evidence_only:
        for name in STATIC:
            shutil.copyfile(EXPLORER / 'site' / name, output / name)
        shutil.copyfile(ROOT / SOCIAL_PREVIEW, output / 'social-preview.png')
        (output / '.nojekyll').touch()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, required=True, help='path to the release perp-platform executable')
    parser.add_argument('--output', type=Path, required=True, help='path to the static build directory')
    parser.add_argument('--evidence-only', action='store_true', help='write the projection without static files')
    args = parser.parse_args()
    build(args.binary.resolve(strict=True), args.output.resolve(), args.evidence_only)
