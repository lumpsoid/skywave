import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/home/app_route.dart';
import 'package:skywave_gui/home/covered_session.dart';
import 'package:skywave_gui/home/route_stack.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';

const info = SessionInfoRoute('s1');

GuiIntent cover(String? sessionId) =>
    GuiIntentAct(action: ActionIntentCoverSession(sessionId: sessionId));

void main() {
  late RouteStack stack;
  late List<GuiIntent> sent;

  setUp(() {
    stack = RouteStack();
    sent = [];
    CoveredSession(stack, sent.add);
    stack.show(listScreen());
  });

  test('names the session under a page once, and none once it is gone', () {
    stack.show(sessionScreen());
    expect(sent, isEmpty);
    stack.open(info, from: stack.live!);
    stack.show(sessionScreen());
    expect(sent, [cover('s1')]);
    stack.close(info);
    expect(sent, [cover('s1'), cover(null)]);
  });

  test('says nothing of a page over the list', () {
    stack.open(const SettingsRoute(), from: stack.live!);
    stack.close(const SettingsRoute());
    expect(sent, isEmpty);
  });

  test('takes the session back when a restarted hub starts on the list', () {
    stack.show(sessionScreen());
    stack.open(info, from: stack.live!);
    sent.clear();
    stack.show(listScreen());
    expect(sent, [cover(null)]);
  });
}
