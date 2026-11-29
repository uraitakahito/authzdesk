# OpenFGA の天井の測り（bench/ceiling.sh）の data: 組 100・区分 1000・関係の組 9,300 と、check の本文 20000 行（鍵を散らす。許すと許さないが混ざる）。
# 使い方: seed.py <store> <model>（OpenFGA の check の本文を checks.jsonl に）
#         seed.py --through（authzdesk の通しの測り（bench/through.sh）。/api/check の本文を through.jsonl に。問いの並びは同じ）
import json, random, sys
random.seed(1)
through = sys.argv[1:] == ["--through"]
if not through:
    store, model = sys.argv[1], sys.argv[2]
T, A = 100, 10
tuples, members = [], {}
for t in range(T):
    ten = f"tenant:webcapture/t{t:03d}"
    tuples.append({"user": "app:webcapture", "relation": "app", "object": ten})
    mgrs = [f"user:idp/m{t:03d}-{i}" for i in range(2)]
    for m in mgrs:
        tuples.append({"user": m, "relation": "manager", "object": ten})
    for a in range(A):
        area = f"area:webcapture/t{t:03d}/a{a}"
        tuples.append({"user": ten, "relation": "tenant", "object": area})
        vs = [f"user:idp/v{t:03d}-{a}-{i}" for i in range(5)]
        es = [f"user:idp/e{t:03d}-{a}-{i}" for i in range(3)]
        for v in vs: tuples.append({"user": v, "relation": "viewer", "object": area})
        for e in es: tuples.append({"user": e, "relation": "editor", "object": area})
        members[area] = mgrs + vs + es
json.dump(tuples, open("tuples.json", "w"))
areas = list(members)
with open("through.jsonl" if through else "checks.jsonl", "w") as f:
    for _ in range(20000):
        area = random.choice(areas)
        # 半分は区分に関わる人、半分はよその区分の人（たいてい false）。
        user = random.choice(members[area] if random.random() < 0.5 else members[random.choice(areas)])
        rel = random.choice(["can_view", "can_edit", "can_manage"])
        if through:
            # authzdesk の区分の名は、型（area:）を付けない字。
            f.write(json.dumps({"subject": user, "relation": rel, "area": area.removeprefix("area:")}) + "\n")
        else:
            f.write(json.dumps({"tuple_key": {"user": user, "relation": rel, "object": area},
                                "authorization_model_id": model, "consistency": "HIGHER_CONSISTENCY"}) + "\n")
print(len(tuples), "tuples")
