"""Independent opener retry timer; visual Node_Mark is the sole success signal."""
from mark_icon import (
    DEFAULT_ICON_ROI,
    DEFAULT_ICON_SIZE,
    DEFAULT_ICON_THRESHOLD,
    format_icon_roi,
)

MARK_DETECT_MODES = ('wa_node', 'debuff_icon', 'both')
MARK_DEFAULTS = {
    'hunter_mark_mode': 'off',
    'hunter_mark_key': '3',
    'hunter_mark_retry_ms': 500,
    'hunter_mark_max_attempts': 2,
    'hunter_mark_detect_mode': 'both',
    'hunter_mark_icon_roi': DEFAULT_ICON_ROI,
    'hunter_mark_icon_size': DEFAULT_ICON_SIZE,
    'hunter_mark_icon_threshold': DEFAULT_ICON_THRESHOLD,
}
MARK_SPELL_ID = 257284  # Documentation/diagnostics only. No game API access.


def mark_settings(profile):
    values = {key: profile.get(key, value) for key, value in MARK_DEFAULTS.items()}
    if values['hunter_mark_mode'] not in ('off', 'pre_combat', 'post_combat'):
        raise ValueError('Unknown Hunter Mark mode')
    key = values['hunter_mark_key']
    if not isinstance(key, str) or len(key) != 1 or not 33 <= ord(key) <= 126:
        raise ValueError('Hunter Mark Key must be one printable ASCII key (for example 3)')
    retry = values['hunter_mark_retry_ms']
    if type(retry) is not int or not 1 <= retry <= 60000:
        raise ValueError('Retry Delay must be 1..60000 ms')
    max_attempts = values['hunter_mark_max_attempts']
    if type(max_attempts) is not int or not 1 <= max_attempts <= 10:
        raise ValueError('Max Attempts must be 1..10')
    detect_mode = values['hunter_mark_detect_mode']
    if detect_mode not in MARK_DETECT_MODES:
        raise ValueError('Unknown Hunter Mark detect mode')
    values['hunter_mark_icon_roi'] = format_icon_roi(values['hunter_mark_icon_roi'])
    icon_size = values['hunter_mark_icon_size']
    if type(icon_size) is not int or not 16 <= icon_size <= 64:
        raise ValueError('Hunter Mark Icon Size must be 16..64 px')
    threshold = values['hunter_mark_icon_threshold']
    if type(threshold) not in (int, float) or not 0.35 <= float(threshold) <= 0.98:
        raise ValueError('Hunter Mark Icon Threshold must be 0.35..0.98')
    values['hunter_mark_icon_threshold'] = round(float(threshold), 3)
    return values

class OpenerMark:
    def __init__(self,key='3',retry_ms=500,max_attempts=2):
        self.key=key;self.retry_ms=retry_ms;self.max_attempts=max_attempts
        self.pending=None;self.attempts=0;self.exhausted=False
    def reset_target(self):
        had=self.pending is not None;self.pending=None;self.attempts=0;self.exhausted=False;return had
    def cancel(self):
        had=self.pending is not None;self.pending=None;return had
    def observe(self,allowed,now):
        if not allowed or self.exhausted:return self.cancel()
        if self.pending is None:self.pending=now  # First try immediately, after current fresh scan.
        return False
    def is_due(self,now):return (not self.exhausted) and self.pending is not None and now>=self.pending
    def attempted(self,now):
        self.attempts+=1
        if self.max_attempts>0 and self.attempts>=self.max_attempts:
            self.exhausted=True;self.pending=None
        else:
            self.pending=now+self.retry_ms/1000
    def command(self):return {'action':'tap','key':self.key}
