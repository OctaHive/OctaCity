#!/usr/bin/env python3
"""Hermetic Source process peer. No network or credential resolution."""
import fcntl
import json
import hashlib
import os
import sys
import time

def event(kind, request_id):
    with open('events.jsonl', 'a', encoding='utf-8') as events:
        fcntl.flock(events, fcntl.LOCK_EX)
        events.write(json.dumps({'event': kind, 'request_id': request_id}) + '\n')

request = json.loads(sys.stdin.readline())
if request['family'] == 'review':
    message = request['message']
    operation = message['command']['operation']
    payload = message['command']['payload']
    intent = payload['read'] if operation == 'workflow_jobs' else payload
    with open('review-requests.jsonl', 'a', encoding='utf-8') as calls:
        calls.write(json.dumps(request) + '\n')
    mode = json.load(open('review-mode.json', encoding='utf-8'))
    if mode.get('pause'):
        with open('review-reading', 'w', encoding='utf-8') as ready:
            ready.write(intent['read_id'])
        while not os.path.exists('release'):
            time.sleep(0.005)
    subject = {key: intent[key] for key in ('read_id', 'configuration_digest', 'item_id')}
    subject['resource_id'] = intent['resource']['resource_id']
    outcome = {'status': 'observed', 'payload': {'subject': subject, 'facts': mode.get('facts')}}
    if 'failure' in mode:
        outcome = {'status': 'failure', 'payload': mode['failure']}
    elif operation == 'reviews':
        page = mode['review_pages'][intent.get('cursor') or '']
        outcome = {'status': 'reviews', 'payload': {**page, 'subject': subject, 'head': intent['head']}}
        if mode.pop('draft_after_review_read', False):
            mode['facts']['draft'] = True
            with open('review-mode.json', 'w', encoding='utf-8') as updated:
                json.dump(mode, updated)
    elif operation == 'workflow_jobs':
        page = mode['job_pages'][payload['suite_id']][intent.get('cursor') or '']
        outcome = {'status': 'workflow_jobs', 'payload': {
            **page, 'subject': subject, 'head': intent['head'], 'suite_id': payload['suite_id']}}
        if facts := mode.pop('facts_after_workflow_jobs', None):
            mode['facts'].update(facts)
            with open('review-mode.json', 'w', encoding='utf-8') as updated:
                json.dump(mode, updated)
    elif operation in ('checks', 'workflow_checks'):
        page = mode.get('check_pages', {}).get(intent.get('cursor') or '', mode)
        outcome = {'status': 'checks', 'payload': {'subject': subject, 'head': intent['head'],
            'items': page.get('checks', []), 'next_cursor': page.get('next_cursor')}}
        if 'coverage' in page:
            outcome['payload']['coverage'] = page['coverage']
    json.dump({'family': 'review', 'message': {'protocol_version': message['protocol_version'],
        'request_id': message['request_id'], 'outcome': outcome}}, sys.stdout)
    sys.stdout.write('\n')
    sys.exit(0)
if request['family'] == 'reporter':
    with open('reporter-requests.jsonl', 'a', encoding='utf-8') as calls:
        fcntl.flock(calls, fcntl.LOCK_EX)
        calls.write(json.dumps(request) + '\n')
    command = request['message']['command']['operation']
    payload = request['message']['command']['payload']
    intent = payload['intent'] if command == 'apply' else payload
    mode = json.load(open('reporter-mode.json', encoding='utf-8')) if os.path.exists('reporter-mode.json') else {}
    if 'failure' in mode:
        json.dump({'family':'reporter', 'message':{'protocol_version':request['message']['protocol_version'], 'request_id':request['message']['request_id'],
            'outcome':{'status':'failure', 'payload':mode['failure']}}}, sys.stdout)
        sys.stdout.write('\n')
        sys.exit(0)
    time.sleep(mode.get('delay', 0))
    if command in ('observe', 'inspect') and mode.get('pause_observe'):
        with open('reporter-observing', 'w', encoding='utf-8') as ready:
            ready.write(intent['projection_id'])
        while not os.path.exists('reporter-release'):
            time.sleep(0.005)
    if command in ('observe', 'inspect') and mode.get('lose_observation_response'):
        sys.stdout.write('{"family":"reporter"')
        sys.exit(0)
    if command in ('inspect', 'apply'):
        fields = mode.get('fieldsets', {}).get(intent['mapping']['identity'], ['a' * 64])
        # One mapping can describe several consecutive business statuses. The
        # composed native-state fixture must distinguish their desired effects.
        desired = json.dumps(intent['effects'], sort_keys=True) if mode.get('source_effects') else intent['mapping']['identity']
        def read_state():
            with open('reporter-state.json', 'a+', encoding='utf-8') as state:
                fcntl.flock(state, fcntl.LOCK_SH)
                state.seek(0)
                text = state.read()
                return json.loads(text) if text else {}
        def plan(values):
            receipt = {key: intent[key] for key in ('projection_id', 'item_id', 'configuration_digest', 'mapping', 'status')}
            receipt.update({'effects': intent['effects']} if 'effects' in intent else {})
            receipt['resource_id'] = intent['resource']['resource_id']
            receipt['matches'] = all(values.get(field) == desired for field in fields)
            token = hashlib.sha256(json.dumps([intent, {field: values.get(field) for field in fields}], sort_keys=True).encode()).hexdigest()
            steps = [] if receipt['matches'] else [{'fields':fields, 'token':token}]
            if mode.get('split_steps'):
                steps = [{'fields':[field], 'token':hashlib.sha256(json.dumps([intent, field, values.get(field)], sort_keys=True).encode()).hexdigest()}
                         for field in fields if values.get(field) != desired]
            return {'receipt':receipt, 'fields':fields, 'steps':steps}
        current = plan(read_state())
        if command == 'apply':
            if mode.get('conflict_on_apply') or payload['step'] not in current['steps']:
                json.dump({'family':'reporter', 'message':{'protocol_version':2, 'request_id':request['message']['request_id'],
                    'outcome':{'status':'failure', 'payload':{'class':'conflict','retry_after_millis':None}}}}, sys.stdout)
                sys.stdout.write('\n')
                sys.exit(0)
            if mode.get('pause_before_apply'):
                with open('reporter-before-apply', 'w', encoding='utf-8') as ready:
                    ready.write(intent['projection_id'])
                while not os.path.exists('reporter-release-before'):
                    time.sleep(0.005)
            with open('reporter-state.json', 'a+', encoding='utf-8') as state:
                fcntl.flock(state, fcntl.LOCK_EX)
                state.seek(0)
                text = state.read()
                values = json.loads(text) if text else {}
                for field in payload['step']['fields']:
                    values[field] = 'human-edit' if mode.get('undo_after_apply') else desired
                state.seek(0)
                state.truncate()
                json.dump(values, state)
            with open('reporter-applied', 'w', encoding='utf-8') as applied:
                applied.write(intent['projection_id'])
            # Opt-in shared native state for the composed pilot; ordinary protocol peers stay isolated.
            if mode.get('source_effects'):
                with open('mode.json', 'r+', encoding='utf-8') as native:
                    fcntl.flock(native, fcntl.LOCK_EX)
                    source_mode = json.load(native)
                    for candidate in source_mode['candidates']:
                        if candidate['item_id'] == intent['item_id']:
                            effects = intent['effects']
                            candidate['labels'] = sorted((set(candidate['labels']) - set(effects['remove'])) | set(effects['add']))
                            if effects.get('state') is not None:
                                candidate['state'] = effects['state']
                    native.seek(0)
                    native.truncate()
                    json.dump(source_mode, native)
            if mode.get('pause_after_apply'):
                with open('reporter-awaiting-response', 'w', encoding='utf-8') as ready:
                    ready.write(intent['projection_id'])
                while not os.path.exists('reporter-release'):
                    time.sleep(0.005)
            if mode.get('lose_project_response'):
                sys.stdout.write('{"family":"reporter"')
                sys.exit(0)
        json.dump({'family':'reporter', 'message':{'protocol_version':2, 'request_id':request['message']['request_id'],
            'outcome':{'status':'progressed' if command == 'apply' else 'planned','payload':plan(read_state())}}}, sys.stdout)
        sys.stdout.write('\n')
        sys.exit(0)
    receipt = {key: intent[key] for key in ('projection_id', 'item_id', 'configuration_digest', 'mapping', 'status')}
    receipt.update({'effects': intent['effects']} if 'effects' in intent else {})
    receipt['resource_id'] = intent['resource']['resource_id']
    receipt['matches'] = os.path.exists('reporter-applied')
    if command == 'project':
        with open('reporter-applied', 'w', encoding='utf-8') as applied:
            applied.write(intent['projection_id'])
        if mode.get('pause_after_apply'):
            with open('reporter-awaiting-response', 'w', encoding='utf-8') as ready:
                ready.write(intent['projection_id'])
            while not os.path.exists('reporter-release'):
                time.sleep(0.005)
        if mode.get('lose_project_response'):
            sys.stdout.write('{"family":"reporter"')
            sys.exit(0)
        receipt['matches'] = True
    json.dump({'family':'reporter', 'message':{'protocol_version':1, 'request_id':request['message']['request_id'],
        'outcome':{'status':'applied' if command == 'project' else 'observed', 'payload':receipt}}}, sys.stdout)
    sys.stdout.write('\n')
    sys.exit(0)
event('start', request['message']['request_id'])
with open('requests.jsonl', 'a', encoding='utf-8') as calls:
    fcntl.flock(calls, fcntl.LOCK_EX)
    calls.write(json.dumps(request) + '\n')
mode = json.load(open('mode.json', encoding='utf-8'))
intent = request['message']['command']['payload']
if request['message']['command']['operation'] == 'scan' and mode.get('pause_scan'):
    with open('ready', 'w', encoding='utf-8') as ready:
        ready.write('ready')
    while not os.path.exists('release'):
        time.sleep(0.005)
if request['message']['command']['operation'] == 'scan' and mode.get('hold'):
    with open('ready', 'w', encoding='utf-8') as ready:
        ready.write('ready')
    cancel = sys.stdin.readline()
    with open('cancelled', 'w', encoding='utf-8') as stopped:
        stopped.write(cancel)
    sys.exit(0)
if request['message']['command']['operation'] == 'authorize':
    if mode.get('deny_access'):
        outcome = {'status': 'failure', 'payload': {'class': 'permanent', 'retry_after_millis': None}}
    else:
        outcome = {'status': 'authorized', 'payload': {'scan_id': intent['scan_id'], 'resource_id': intent['resource']['resource_id'], 'configuration_digest': intent['configuration_digest']}}
elif 'failure' in mode:
    outcome = {'status': 'failure', 'payload': mode['failure']}
elif request['message']['command']['operation'] == 'preview':
    selections = [intent['selection']] + intent.get('additional_selections', [])
    candidates = [{key: candidate[key] for key in ('item_id', 'display_id', 'title', 'state', 'labels')} for candidate in mode.get('candidates', [])[:intent['max_items']]]
    for candidate in candidates:
        candidate['selections'] = [{'selection': selection, 'reasons': []} for selection in selections]
    payload = {key: intent[key] for key in ('scan_id', 'configuration_digest')}
    payload.update(resource_id=intent['resource']['resource_id'], candidates=candidates, next_cursor=None)
    outcome = {'status': 'previewed', 'payload': payload}
else:
    time.sleep(mode.get('delay', 0))
    candidates = mode.get('candidates', [])
    payload = {key: intent[key] for key in ('scan_id', 'configuration_digest', 'selection')}
    payload.update(resource_id=intent['resource']['resource_id'], candidates=candidates, next_cursor=None)
    if intent.get('additional_selections'):
        selections = [intent['selection']] + intent['additional_selections']
        payload['matching_selections'] = [[selections[i] for i in candidate.pop('matches', [0])] for candidate in candidates]
    outcome = {'status': 'page', 'payload': payload}
event('finish', request['message']['request_id'])
json.dump({'family': 'source', 'message': {'protocol_version': 1, 'request_id': request['message']['request_id'], 'outcome': outcome}}, sys.stdout)
sys.stdout.write('\n')
