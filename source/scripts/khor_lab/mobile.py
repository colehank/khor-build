"""Small W3C client for the pinned Appium/XCUITest simulator probe."""
from contextlib import suppress
import json
import math
import os
from pathlib import Path
import subprocess
import time
import xml.etree.ElementTree as ET
from urllib.request import Request, urlopen
from urllib.error import HTTPError


class WebViewObservationTimeout(ValueError):
    """The native observation channel has not answered before its deadline."""


def capture_keyboard_diagnostic(samples, name, observe):
    """Keep optional observation failures without changing the primary gate."""
    stage = {'after_error': 1, 'touch_events': 2}.get(name)
    if stage is None:
        raise ValueError('Unknown keyboard diagnostic stage')
    try:
        samples[name] = observe()
    except Exception as error:
        kind = (1 if isinstance(error, WebViewObservationTimeout) else
                2 if isinstance(error, ValueError) else 3 if isinstance(error, OSError) else 4)
        samples.setdefault('observation_failures', []).append({'stage': stage, 'kind': kind})


def native_keyboard_observation(path):
    """A completed UIKit notification, never inferred from WebView focus/size."""
    if not path.is_file():
        return None
    value = json.loads(path.read_text())
    frame = value.get('frame')
    if (value.get('schema') != 1 or not isinstance(value.get('launch'), str) or not value['launch']
            or type(value.get('pid')) is not int or value['pid'] <= 0
            or type(value.get('sequence')) is not int or value['sequence'] < 0
            or value.get('event') not in ('initial', 'shown', 'hidden', 'frame')
            or type(value.get('visible')) is not bool
            or not isinstance(frame, list) or len(frame) != 4
            or not all(type(n) in (int, float) and math.isfinite(n) for n in frame)):
        raise ValueError('Invalid native UIKit keyboard observation')
    if value['visible'] and (value['sequence'] == 0 or value['event'] in ('initial', 'hidden') or frame[2] <= 0 or frame[3] <= 0):
        raise ValueError('Native keyboard presence lacks a completed UIKit frame')
    return value


def wait_for_appium(server, request, timeout=60):
    deadline = time.monotonic() + timeout
    while (remaining := deadline - time.monotonic()) > 0:
        if server.poll() is not None:
            raise ValueError('Appium stopped before accepting the simulator session')
        try:
            if request('GET', '/status', timeout=min(2, remaining))['ready']:
                return
        except OSError:
            pass
        remaining = deadline - time.monotonic()
        if remaining > 0:
            time.sleep(min(.2, remaining))
    raise ValueError(f'Appium was not ready within {timeout}s; simulator session was not created')


def keyboard_probe(cache, simulator, identifier, entry, report, *, terminal_documents=None, paste_text=None):
    tools = cache / 'mobile-tools/appium-3.9.0-xcuitest-12.12.4'
    binary = tools / 'node_modules/.bin/appium'
    environment = dict(os.environ, APPIUM_HOME=str(tools / 'drivers'))
    if not binary.exists():
        subprocess.run(['npm', 'install', '--prefix', str(tools), '--no-audit', '--no-fund',
                        'appium@3.9.0', 'appium-xcuitest-driver@12.12.4'], check=True, timeout=900)
    if not (tools / 'drivers/node_modules/appium-xcuitest-driver/package.json').exists():
        subprocess.run([str(binary), 'driver', 'install', '--source', 'local',
                        str(tools / 'node_modules/appium-xcuitest-driver')], env=environment, check=True, timeout=900)
    origin = 'http://127.0.0.1:4727'
    def request(method, path, value=None, timeout=240):
        body = json.dumps(value).encode() if value is not None else None
        try:
            with urlopen(Request(origin + path, method=method, data=body,
                                 headers={'Content-Type':'application/json'}), timeout=timeout) as response:
                result = json.load(response)['value']
        except HTTPError as error:
            message = json.loads(error.read()).get('value', {}).get('message', str(error))
            raise ValueError(message[:4000]) from None
        if isinstance(result, dict) and result.get('error'):
            raise ValueError(result['message'])
        return result
    session = None
    with (report / 'appium.log').open('w') as log:
        server = subprocess.Popen([str(binary), '--address', '127.0.0.1', '--port', '4727',
                                   '--log-no-colors', '--log-level', 'info'], env=environment, stdout=log, stderr=subprocess.STDOUT)
        try:
            wait_for_appium(server, request)
            capabilities = {
                'platformName':'iOS', 'appium:automationName':'XCUITest', 'appium:udid':simulator,
                'appium:bundleId':identifier, 'appium:noReset':True,
                # Keep the app locale deterministic. SpringBoard consent can
                # still retain the host language on an already booted device.
                'appium:language':'en', 'appium:locale':'en_US',
                'appium:connectHardwareKeyboard':False, 'appium:forceSimulatorSoftwareKeyboardPresence':True,
                'appium:newCommandTimeout':180, 'appium:webviewConnectTimeout':60000}
            if terminal_documents:
                # Keep the already booted hosted simulator. Opening its UI
                # would restart it while WebDriverAgent is being prepared.
                capabilities.update({'appium:isHeadless':True, 'appium:skipLogCapture':True,
                                     'appium:wdaLaunchTimeout':180000, 'appium:showXcodeLog':True})
            result = request('POST', '/session', {'capabilities': {'alwaysMatch': capabilities}},
                             timeout=600 if terminal_documents else 240)
            session = '/session/' + result['sessionId']
            def command(path, value=None, method='POST'):
                return request(method, session + path, value)
            def evaluate(script, args=None):
                return command('/execute/sync', {'script':script, 'args':args or []})
            def main_context():
                deadline = time.monotonic() + 60
                observed = {}
                while time.monotonic() < deadline:
                    contexts = command('/contexts', method='GET')
                    observed['contexts'] = contexts
                    for context in contexts:
                        if not context.startswith('WEBVIEW'):
                            continue
                        try:
                            command('/context', {'name':context})
                            document = evaluate('return {lab:!!window.__KHOR_LAB__,url:location.href,title:document.title,ready:document.readyState,text:document.body?.innerText.slice(0,400),scripts:[...document.scripts].map(s=>s.src)}')
                            observed[context] = document
                            if document.get('lab'):
                                return
                        except Exception as error:
                            observed[context] = str(error)
                    time.sleep(1)
                (report / 'webviews.json').write_text(json.dumps(observed, indent=2))
                command('/context', {'name':'NATIVE_APP'})
                (report / 'native-source.xml').write_text(command('/source', method='GET'))
                subprocess.run(['xcrun','simctl','io',simulator,'screenshot',str(report / 'ios-webview-failure.png')], check=True, timeout=30)
                raise ValueError('The actual Khor Lab WebView is not available for inspection: ' + json.dumps(observed))
            if terminal_documents:
                return terminal_keyboard_check(command, terminal_documents, simulator, report, paste_text=paste_text)
            main_context()
            command('/timeouts', {'script':30000})
            seed = '''const done=arguments[arguments.length-1]; (async()=>{
              const invoke=window.__TAURI_INTERNALS__.invoke;
              const devices=await invoke('devices'); const me=devices.find(d=>d.me);
              if(!me)throw Error('Missing actual local backend');
              const tab=await invoke('tabs_open',{kind:'page',device:me.id,url:arguments[0]});
              localStorage.setItem('khor.place',JSON.stringify({landing:'browser',screen:'detail'}));
              return {device:me.id,tab,realBackend:true};
            })().then(done,e=>done({error:String(e)}));'''
            backend = command('/execute/async', {'script':seed, 'args':[entry.replace('/app/', '/lab/example')]})
            if backend.get('error'):
                raise ValueError(backend['error'])
            evaluate('location.reload();return true')
            time.sleep(3)
            main_context()
            for _ in range(60):
                opened = evaluate("const row=document.querySelector('[data-side-row=\"'+CSS.escape(arguments[0])+'\"] [data-side-open]');if(!row)return false;row.click();return true", [backend['tab']])
                if opened:
                    break
                time.sleep(.2)
            else:
                raise ValueError('The actual browser list did not offer the newly opened backend tab')
            point = None
            for _ in range(60):
                point = evaluate('const el=document.querySelector("[data-session-deck] [data-deck-title]");if(!el)return null;const r=el.getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2}')
                if point:
                    break
                time.sleep(1)
            if not point:
                raise ValueError('The real browser address pill is missing')
            evaluate("window.__labNativeAddressClicks=[];window.addEventListener('click',event=>{window.__labNativeAddressClicks.push({title:!!event.target.closest('[data-deck-title]'),detail:event.detail})},true);return true")
            command('/context', {'name':'NATIVE_APP'})
            deadline = time.monotonic() + 30
            while time.monotonic() < deadline:
                source = command('/source', method='GET')
                buttons = [node for node in ET.fromstring(source).iter()
                           if node.get('type') == 'XCUIElementTypeButton' and node.get('visible') == 'true']
                hit = next((node for node in buttons
                            if float(node.get('x','0')) <= point['x'] <= float(node.get('x','0')) + float(node.get('width','0'))
                            and float(node.get('y','0')) <= point['y'] <= float(node.get('y','0')) + float(node.get('height','0'))), None)
                if hit is not None:
                    (report / 'native-address-ready.xml').write_text(source)
                    break
                time.sleep(.2)
            else:
                (report / 'native-address-missing.xml').write_text(source)
                raise ValueError('The native title button is not ready at the actual DOM address rectangle')
            command('/execute/sync', {'script':'mobile: tap', 'args':[point]})
            visible = []
            for _ in range(30):
                visible = command('/elements', {'using':'class name','value':'XCUIElementTypeKeyboard'})
                if visible:
                    break
                time.sleep(.2)
            subprocess.run(['xcrun','simctl','io',simulator,'screenshot',str(report / 'ios-keyboard.png')], check=True, timeout=30)
            if not visible:
                main_context()
                state = evaluate('return {clicks:window.__labNativeAddressClicks,focus:document.activeElement?.outerHTML.slice(0,400),fields:[...document.querySelectorAll("[data-page-address]")].map(input=>({html:input.outerHTML,visibility:getComputedStyle(input).visibility})),text:document.body.innerText.slice(-1000)}')
                (report / 'native-address-failure.json').write_text(json.dumps(state,indent=2))
                raise ValueError('Tapping the ready native browser title did not show the iOS software keyboard: ' + json.dumps(state))
            main_context()
            focused = evaluate('return document.activeElement?.matches("[data-page-address]") === true')
            if not focused:
                raise ValueError('The iOS keyboard is visible but the browser address does not own focus')
            css = Path.cwd() / 'apps/gui/src/styles/app.css'
            original = css.read_bytes()
            address = evaluate('window.__labNativeHotIdentity="same-document";return document.activeElement.value')
            try:
                css.write_bytes(original + b'\n:root { --lab-native-hot-proof: received; }\n')
                deadline = time.monotonic() + 20
                while time.monotonic() < deadline:
                    if evaluate('return getComputedStyle(document.documentElement).getPropertyValue("--lab-native-hot-proof").trim()') == 'received':
                        break
                    time.sleep(.2)
                else:
                    raise ValueError('The native WebView did not receive the source CSS hot update')
                if evaluate('return window.__labNativeHotIdentity') != 'same-document':
                    raise ValueError('The native hot update reloaded the document')
                if evaluate('return document.activeElement?.value') != address:
                    raise ValueError('The native hot update lost the active address editor')
            finally:
                css.write_bytes(original)
            return dict(keyboard_verified=True, native_hmr_verified=True, real_backend=backend, automation='Appium 3.9.0 / XCUITest 12.12.4',
                        session_browser_native_verified=False, human_accepted=False)
        finally:
            if session:
                try:
                    request('DELETE', session)
                except OSError:
                    pass
            server.terminate()
            try:
                server.wait(timeout=20)
            except subprocess.TimeoutExpired:
                server.kill()


def wait_for_terminal_paste(command, read_input, expected):
    # A cold SpringBoard accessibility snapshot can take over a minute.
    # Retry only a recognized paste-consent button while observing the original
    # tap. Never accept an unrelated alert or choose a button by its position.
    deadline = time.monotonic() + 180
    consent = 'not observed'
    accepted = False
    while True:
        try:
            chunks = read_input()
        except WebViewObservationTimeout:
            # The native observation channel can pause during a paste.
            # Give the named consent action its turn, then observe
            # the original paste again within the same overall deadline.
            chunks = []
        if chunks:
            if chunks != [expected]:
                raise ValueError('Unexpected terminal input from a single paste tap')
            return
        if time.monotonic() >= deadline:
            raise ValueError(f'A single tap delivered no iOS clipboard input (Allow Paste: {consent})')
        if not accepted:
            try:
                buttons = command('/execute/sync', {'script': 'mobile: alert',
                                                    'args': [{'action': 'getButtons'}]})
                labels = [label for label in buttons if label in ('Allow Paste', '允许粘贴')] if isinstance(buttons, list) else []
                if len(labels) != 1:
                    raise ValueError('No unambiguous recognized paste-consent button')
                command('/execute/sync', {'script': 'mobile: alert',
                                          'args': [{'action': 'accept', 'buttonLabel': labels[0]}]})
            except ValueError:
                consent = 'rejected'
            else:
                accepted = True
                consent = 'accepted'
        time.sleep(.12)


def terminal_keyboard_check(command, documents, simulator, report, *, paste_text=None):
    """Tap the production terminal in WKWebView and observe UIKit's keyboard."""
    samples = {}
    serial = 0
    keyboard_launch = None
    state = """const ready = location.pathname === '/app/' && window.__KHOR_LAB__?.scene === 'terminal';
      const box = document.querySelector('[data-terminal]');
      const term = box?.__xterm;
      if (!ready || !term || !term.rows)
        return {ready, page:location.pathname, document:document.readyState, rows:0, prompt:false,
          rootChildren:document.querySelector('#root')?.childElementCount,
          textLength:document.body?.innerText.length??0};
      const r = box.getBoundingClientRect(), picker = document.querySelector('[data-files-panel]');
      const buffer = term.buffer.active;
      const prompt = buffer.getLine(buffer.baseY + buffer.cursorY)?.translateToString(true).trimEnd() === 'preview %';
      return {ready, rows:term.rows, cols:term.cols, height:r.height, bottom:r.bottom,
        screen:document.documentElement.clientHeight, visible:visualViewport.height,
        prompt, mode:term.textarea.inputMode, panel:picker&&picker.getBoundingClientRect().toJSON()};"""

    def wait_for(read, allowed, label, *, timeout=15, error=ValueError):
        last = None
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            last = read()
            if allowed(last):
                return last
            time.sleep(.12)
        raise error(f'{label}: {last!r}')

    def evaluate(script, *, timeout=15):
        nonlocal serial
        serial += 1
        request = documents / 'keyboard-command.json'
        pending = request.with_suffix('.tmp')
        pending.write_text(json.dumps({'serial': serial, 'script': script}))
        pending.replace(request)
        reply = documents / 'keyboard-observation.json'
        def read():
            return json.loads(reply.read_text()) if reply.is_file() else {}
        result = wait_for(read, lambda value: value.get('serial') == serial,
                          'WKWebView did not answer an observation', timeout=timeout,
                          error=WebViewObservationTimeout)
        if 'error' in result:
            code = result.get('error_code', 0)
            raise ValueError(f'WKWebView observation failed (native code {code if type(code) is int else 0})')
        return result.get('value')

    def native_keyboard():
        nonlocal keyboard_launch
        observation = native_keyboard_observation(documents / 'keyboard-native.json')
        if observation is None:
            return None  # Unknown is not a hidden keyboard.
        if keyboard_launch is not None and keyboard_launch != observation['launch']:
            raise ValueError('The native keyboard probe relaunched during the interaction')
        keyboard_launch = observation['launch']
        seen = samples.setdefault('native_keyboard', [])
        if not seen or seen[-1]['sequence'] != observation['sequence']:
            seen.append(observation)
        return observation['visible']

    def tap(script, keyboard=None, *, phase=0):
        observation = """const point=(()=>{%s})();if(!point)return null;
          const hit=document.elementFromPoint(point.x,point.y), key=hit?.closest('[data-term-key]')?.getAttribute('data-term-key');
          const hitCode=({attach:1,tab:5,backtab:6,paste:7})[key]??(hit?.closest('[data-terminal]')?2:
            hit?.closest('[data-files-done]')?3:hit?.closest('[data-files-send]')?4:0);
          return {point,hitCode,at:performance.now(),visible:visualViewport.height,screen:document.documentElement.clientHeight};""" % script
        target = wait_for(lambda: evaluate(observation), bool, 'No visible tap target')
        point = target['point']
        samples.setdefault('tap_requests', []).append(dict(target, keyboard=keyboard, phase=phase, serial=serial))
        command('/execute/sync', {'script':'mobile: tap', 'args':[point]})
        if keyboard is not None:
            wait_for(native_keyboard, lambda visible: visible == keyboard, 'Wrong UIKit keyboard state')

    def button(selector):
        return f"""const button=document.querySelector({json.dumps(selector)});
          const box=button?.getBoundingClientRect();
          if(!box?.width||!box.height||button.disabled)return null;
          const point={{x:box.x+box.width/2,y:box.y+box.height/2}};
          const hit=document.elementFromPoint(point.x,point.y);
          return hit&&button.contains(hit)?point:null;"""

    def sizes():
        return evaluate("return await (await fetch('/api/__ai_preview/terminal-sizes',"
                        "{method:'POST',body:'{}'})).json();")

    def grid(value):
        return {key:value[key] for key in ('rows','cols','height','bottom')}

    try:
        # A successful JavaScript call can come from about:blank or a Lab
        # document whose fixture has not attached. Give startup its own
        # deadline; each subsequent interaction keeps its shorter deadline.
        started = time.monotonic()
        startup_timeout = 90
        opened_fixture = False

        def read_startup():
            nonlocal opened_fixture
            observation = evaluate(state, timeout=max(0, started + startup_timeout - time.monotonic()))
            samples['startup'] = observation
            if observation and observation['ready'] and not observation['rows'] and not opened_fixture:
                # The Lab's auto-open observer expires while a slow hosted
                # simulator is still loading the list. Open the visible row.
                opened_fixture = evaluate("""if (document.querySelector('[data-session-screen]')) return false;
                  const row = document.querySelector('[data-row="shell/layout-lab"] [data-row-open]');
                  if (!row?.getClientRects().length) return false;
                  // A cold terminal mount can synchronously render in the
                  // click. Acknowledge this observation before opening it.
                  setTimeout(() => row.click(), 0);
                  return true;""", timeout=max(0, started + startup_timeout - time.monotonic()))
            return observation

        down = wait_for(read_startup, lambda s: s and s['ready'] and s['rows'] > 10 and s['prompt'],
                        'Terminal fixture never rendered its input prompt', timeout=startup_timeout)
        print(f'Terminal fixture ready {time.monotonic() - started:.1f}s after Appium was ready')
        samples['down'] = down
        evaluate("""window.__keyboardTouchTrace=[];
          const nodes=new WeakMap();let nextNode=0;
          const identity=node=>{if(!node)return null;if(!nodes.has(node))nodes.set(node,++nextNode);return nodes.get(node);};
          const record=(event,phase)=>{
            const field=document.querySelector('[data-terminal] .xterm-helper-textarea');
            const key=document.querySelector('[data-term-key="attach"]');
            const target=event.target instanceof Element?event.target.closest('[data-term-key],button,input,textarea'):null;
            window.__keyboardTouchTrace.push({event:event.type,phase,trusted:event.isTrusted,
              stamp:event.timeStamp,now:performance.now(),prevented:event.defaultPrevented,
              targetId:identity(event.target),keyId:identity(key),connected:event.target?.isConnected,
              target:target?.getAttribute('data-term-key')??target?.tagName??null,
              expanded:key?.getAttribute('aria-expanded')??null,disabled:key?.disabled??null,
              panel:!!document.querySelector('[data-files-panel]'),mode:field?.inputMode??null,
              focused:document.activeElement===field,visible:visualViewport.height});
            if(window.__keyboardTouchTrace.length>160)window.__keyboardTouchTrace.shift();
          };
          for(const type of ['pointerdown','pointerup','pointercancel','touchstart','touchend','mousedown','mouseup','mousemove','click','focusin','focusout'])
            document.addEventListener(type,event=>{record(event,'capture');setTimeout(()=>record(event,'after'),0);},true);""")
        tap("""const term=document.querySelector('[data-terminal]')?.__xterm;
          if(!term) return null;
          const screen=term.element.querySelector('.xterm-screen').getBoundingClientRect();
          const buffer=term.buffer.active;
          const line=buffer.cursorY+buffer.baseY;
          if (!buffer.getLine(line)?.translateToString(true).startsWith('preview %')) return null;
          const row=line-buffer.viewportY;
          const point = {x:screen.x+(buffer.cursorX+.5)*screen.width/term.cols,
                         y:screen.y+(row+.5)*screen.height/term.rows};
          return document.elementFromPoint(point.x, point.y)?.closest('[data-terminal]') ? point : null;""", keyboard=True, phase=1)
        up = wait_for(lambda:evaluate(state), lambda s:s and s['rows']<down['rows'] and
                      s['height']<down['height'], 'UIKit keyboard covered an unfitted terminal')
        samples['keyboard'] = up
        resized = wait_for(sizes, lambda rows:rows and rows[-1]['rows']==up['rows'], 'PTY never received the smaller grid')
        attach = button('[data-term-key="attach"]')
        for index, close in enumerate(('cancel','toggle','send')):
            tap(attach, keyboard=False, phase=2+index*2)
            panel = wait_for(lambda:evaluate(state), lambda s:s and s['panel'] and
                             s['visible']>=s['screen']-1, 'Picker failed to replace the system keyboard')
            samples[close] = panel
            expected_top = up['visible']
            if abs(panel['panel']['top']-expected_top)>2 or abs(panel['panel']['bottom']-panel['screen'])>2:
                raise ValueError(f'Picker is outside the keyboard band: {panel}')
            if grid(panel) != grid(up) or sizes() != resized:
                raise ValueError(f'Opening attachments resized the terminal: {panel}')
            if close == 'send':
                evaluate("""const input=document.querySelector('[data-files-input]');
                  const selected=new DataTransfer();
                  selected.items.add(new File(['keyboard'], 'keyboard.txt'));
                  input.files=selected.files;
                  input.dispatchEvent(new Event('change',{bubbles:true}));""")
            # A keyboard-band picker exits through the attachment key; its
            # standalone close icon is only present in the uncovered overlay.
            cancel = button('[data-files-done]')
            target = attach if close == 'toggle' or close == 'cancel' and not evaluate(cancel) else (
                cancel if close == 'cancel' else button('[data-files-send]'))
            tap(target, keyboard=True, phase=3+index*2)
            returned = wait_for(lambda:evaluate(state), lambda s:s and not s['panel'] and
                                abs(s['visible']-up['visible'])<=1, 'Original keyboard did not return')
            if grid(returned) != grid(up) or sizes() != resized:
                raise ValueError(f'Closing attachments resized the terminal: {returned}')
            samples[f'after_{close}'] = returned
        evaluate("""window.__tabProbe = [];
          document.querySelector('[data-terminal]').__xterm.onData(value => window.__tabProbe.push(value));""")
        for key, expected in (('tab', '\t'), ('backtab', '\x1b[Z')):
            selector = f'[data-term-key="{key}"]'
            evaluate(f"document.querySelector({json.dumps(selector)}).scrollIntoView({{block:'nearest',inline:'center'}});")
            for side in ('left', 'right'):
                position = f"""const cap=document.querySelector({json.dumps(selector)});
                  const box=cap.getBoundingClientRect();
                  const row=cap.closest('[data-term-keys-scroll]').getBoundingClientRect();
                  const left=Math.max(box.left,row.left), right=Math.min(box.right,row.right);
                  if(right-left<12) return null;
                  return {{x:{'left+5' if side == 'left' else 'right-5'},y:box.y+box.height/2}};"""
                tap(position, keyboard=True, phase=10 if key=='tab' else 11)
                actual = evaluate('return window.__tabProbe.splice(0);')
                if actual != [expected]:
                    raise ValueError(f'{key} from the {side} edge sent an unexpected key sequence')
        samples['tab_key_edges'] = True
        if paste_text is not None:
            evaluate("""await new Promise(resolve =>
              document.querySelector('[data-terminal]').__xterm.write('\x1b[?2004h', resolve));""")
            selector = '[data-term-key="paste"]'
            evaluate(f"document.querySelector({json.dumps(selector)}).scrollIntoView({{block:'nearest',inline:'center'}});")
            expected = f'\x1b[200~{paste_text}\x1b[201~'

            def copied_input():
                return evaluate('return window.__tabProbe.slice();')

            for _ in range(2):
                tap(button(selector), phase=20)
                wait_for_terminal_paste(command, copied_input, expected)
                evaluate('window.__tabProbe.length = 0;')
                if not native_keyboard():
                    raise ValueError('Pasting dismissed the terminal keyboard')
                if not evaluate(f"""const key=document.querySelector({json.dumps(selector)});
                  return !!key?.getBoundingClientRect().width && getComputedStyle(key).opacity === '1';"""):
                    raise ValueError('The paste key disappeared after tapping it')
            samples['native_paste_twice'] = True
        return dict(terminal_keyboard_verified=True, samples=samples, pty_resizes=resized,
                    automation='Appium 3.9.0 / XCUITest 12.12.4', human_accepted=False)
    except Exception:
        capture_keyboard_diagnostic(samples, 'after_error', lambda: evaluate(state, timeout=3))
        raise
    finally:
        capture_keyboard_diagnostic(samples, 'touch_events', lambda:
            json.loads(evaluate('return JSON.stringify(window.__keyboardTouchTrace ?? []);', timeout=3)))
        (report / 'terminal-keyboard-samples.json').write_text(json.dumps(samples, indent=2))
        for name in ('keyboard-webview.json', 'keyboard-navigation.json', 'keyboard-native.json', 'keyboard-observer.json'):
            diagnostic = documents / name
            if diagnostic.is_file():
                (report / name).write_bytes(diagnostic.read_bytes())
