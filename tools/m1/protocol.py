"""Check text and parallel function calls through both local platform routes."""
import asyncio
import json
import aiohttp
from cluster import base, cluster
from verify import setup


async def exercise(platform):
    with cluster() as (nodes, users, db, _):
        async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
            _, member, _, grant, _ = await setup(client, nodes, users, platform)
            db.execute("""create table bindings(call_id bigint primary key, phase text);
                create function capture_binding() returns trigger language plpgsql as $$
                begin insert into bindings values(new.id,new.state); return new; end $$;
                create trigger observe_binding after update of output_attempt on calls
                for each row when (old.output_attempt is null and new.output_attempt is not null)
                execute function capture_binding()""")
            for api, data, terminal in [
                ("responses", dict(input="hello"), "response.completed"),
                ("messages", dict(system="brief",messages=[dict(role="user",content="hello")],max_tokens=12), "message_stop")
            ]:
                def request(**fields):
                    return client.post(member.origin+"/v1/"+api, headers={"x-api-key":grant["delivery"]},
                                       json={"model":"local",**data,**fields})
                async with request(tools=[{}]) as resp:
                    assert resp.status in (400,422)
                async with request() as resp:
                    assert resp.status==200
                    doc=await resp.json()
                    assert doc["id"]==resp.headers["x-call-id"]
                    assert doc["usage"]["input_tokens"]+doc["usage"]["output_tokens"]==18
                    parts=doc.get("content") or doc["output"][0]["content"]
                    assert parts[0]["text"]=="Simulation complete."
                field, kind = ("input","input_text") if api=="responses" else ("messages","text")
                parts = [dict(type=kind,text=t) for t in ["hel","lo"]]
                history = [dict(role="user",content=parts)]
                for bad in [dict(type="image",text="x"),dict(type=kind,text="x",extra=True),
                            dict(type="text" if api=="responses" else "input_text",text="x")]:
                    async with request(**{field:[dict(role="user",content=parts+[bad])]}) as resp:
                        assert resp.status in (400,422)
                async with request(stream=True,**{field:history}) as resp:
                    assert resp.status==200
                    frames=[json.loads(line[6:]) async for line in resp.content if line.startswith(b"data: ")]
                    assert frames[-1]["type"]==terminal and sum(f["type"]==terminal for f in frames)==1
                    if api=="responses":
                        assert [f["sequence_number"] for f in frames]==list(range(len(frames)))
                        assert frames[-1]["response"]["id"]==resp.headers["x-call-id"]
                    else:
                        assert frames[0]["message"]["id"] == resp.headers["x-call-id"]
                        if platform=="compatible":
                            assert frames[0]["message"]["usage"] == dict(input_tokens=10, output_tokens=0)
                            assert frames[-2]["usage"] == dict(output_tokens=8)
                        assert [f["type"] for f in frames]==["message_start","content_block_start",
                            "content_block_delta","content_block_stop","message_delta","message_stop"]
            assert db.execute("select count(*),sum(amount) from calls where state='settled'").fetchone()==(4,72)
            assert db.execute("""select count(*) from attempts a join calls c
                on a.call_id=c.id and a.id=c.output_attempt and c.generation=a.ordinal""").fetchone()==(4,)
            assert db.execute("select count(*) from attempts").fetchone()==(4,)
            bindings=dict(db.execute("select phase,count(*) from bindings group by phase"))
            assert sum(bindings.values())==4
            assert db.execute("select input_units,units from observations").fetchall()==[(10,18)]*4
            print(platform, "Messages and Responses JSON and SSE metering passed",bindings)


FUNCTIONS = [
    dict(name=name, parameters=dict(type="object", properties={field: {"type":"string"}},
         required=[field], additionalProperties=False))
    for name, field in [("lookup", "item"), ("compare", "other")]
]
RESPONSE_TOOLS = [dict(type="function", **f) for f in FUNCTIONS]
EXPECTED = [{"item":"sample"}, {"other":"sample"}]


def check_functions(calls):
    assert [c["name"] for c in calls] == [f["name"] for f in FUNCTIONS]
    assert len({c["id"] for c in calls if c["id"]}) == 2
    assert [c["args"] for c in calls] == EXPECTED


def check_response(output):
    check_functions([dict(id=c["call_id"], name=c["name"], args=json.loads(c["arguments"])) for c in output])


async def tools(client, member, headers, platform, db):
    messages = [dict(role="user", content="lookup")]
    for api, fields in [
        ("responses", dict(input="lookup", tools=RESPONSE_TOOLS)),
        ("messages", dict(messages=messages, max_tokens=12,
                          tools=[dict(name=f["name"], input_schema=f["parameters"]) for f in FUNCTIONS])),
        ("chat/completions", dict(messages=messages, tools=[dict(type="function", function=f) for f in FUNCTIONS]))
    ]:
        for stream in [False, True]:
            async with client.post(member.origin+"/v1/"+api, headers=headers,
                    json=dict(model="local", stream=stream, **fields)) as res:
                assert res.status == 200, (api, res.status)
                if stream:
                    events = [json.loads(line[6:]) async for line in res.content
                              if line.startswith(b"data: ") and line.strip()!=b"data: [DONE]"]
                else:
                    obj = await res.json()
                if api == "messages":
                    if stream:
                        count = 4 if platform == "compatible" else 2
                        assert [e["index"] for e in events[1:-2]] == [i for i in range(count) for _ in range(3)]
                        if platform == "compatible":
                            assert events[2]["delta"] == dict(type="text_delta", text="Checking.")
                            assert events[8]["delta"] == dict(type="text_delta", text="Also checking.")
                            assert events[0]["message"]["usage"] == dict(input_tokens=10,output_tokens=0)
                        assert events[-2]["delta"]["stop_reason"] == "tool_use"
                        assert events[-1]["type"] == "message_stop"
                        blocks = [dict(events[i]["content_block"], input=json.loads(events[i+1]["delta"]["partial_json"]))
                                  for i in range(1, len(events)-2, 3) if events[i]["content_block"]["type"]=="tool_use"]
                    else:
                        blocks = obj["content"]
                        if platform == "compatible":
                            assert blocks[0] == dict(type="text",text="Checking.")
                            assert blocks[2] == dict(type="text",text="Also checking.")
                            blocks = blocks[1::2]
                    check_functions([dict(id=b["id"], name=b["name"], args=b["input"]) for b in blocks])
                elif api == "responses":
                    if stream:
                        assert events[-1]["type"] == "response.completed"
                        assert [e["sequence_number"] for e in events] == list(range(len(events)))
                        obj = events[-1]["response"]
                        assert [e["item"] for e in events if e["type"] == "response.output_item.done"] == obj["output"]
                    check_response(obj["output"])
                else:
                    if stream:
                        assert events[-1]["choices"][0]["finish_reason"] == "tool_calls"
                        calls = events[0]["choices"][0]["delta"]["tool_calls"]
                        assert [c["index"] for c in calls] == [0,1]
                    else:
                        calls = obj["choices"][0]["message"]["tool_calls"]
                    check_functions([dict(id=c["id"], name=c["function"]["name"],
                                          args=json.loads(c["function"]["arguments"])) for c in calls])

                if stream:
                    continue
                # Feed the actual assistant output back in reverse result order.
                # Neither a partial set nor a duplicate result may reach A.
                if api == "messages":
                    results = [dict(type="tool_result", tool_use_id=b["id"], content=b["name"])
                               for b in reversed(blocks)]
                    if platform == "simulated":
                        # Chat cannot preserve text between two function calls.
                        mixed = [blocks[0], dict(type="text", text="between"), blocks[1]]
                        invalid = messages + [dict(role="assistant",content=mixed), dict(role="user",content=results)]
                        before = db.execute("select count(*) from calls").fetchone()
                        async with client.post(member.origin+"/v1/"+api,headers=headers,
                                json=dict(model="local", **(fields | dict(messages=invalid)))) as response:
                            assert response.status == 422
                        assert db.execute("select count(*) from calls").fetchone() == before
                elif api == "responses":
                    results = [dict(type="function_call_output", call_id=c["call_id"], output=c["name"])
                               for c in reversed(obj["output"])]
                else:
                    results = [dict(role="tool", tool_call_id=c["id"], content=c["function"]["name"])
                               for c in reversed(calls)]
                for returned in [results[:1], results[:1]*2, results]:
                    if api == "messages":
                        history = dict(messages=messages + [dict(role="assistant", content=obj["content"]),
                                                           dict(role="user", content=returned)])
                    elif api == "responses":
                        history = dict(input=messages + obj["output"] + returned)
                    else:
                        history = dict(messages=messages + [obj["choices"][0]["message"]] + returned)
                    payload = dict(model="local", **(fields | history))
                    native = api == "messages" and platform == "compatible"
                    payload["stream"] = native
                    async with client.post(member.origin+"/v1/"+api, headers=headers, json=payload) as result:
                        if returned != results:
                            assert result.status == 400 and "x-call-id" not in result.headers
                        else:
                            assert result.status == 200
                            if native:
                                frames = [json.loads(line[6:]) async for line in result.content if line.startswith(b"data: ")]
                                assert [e["index"] for e in frames[1:-2]] == [0,0,0,1,1,1]
                                assert [e["delta"]["text"] for e in frames if e["type"] == "content_block_delta"] == ["Simulation ", "complete."]
                                assert frames[-1]["type"] == "message_stop"
                            else:
                                assert "Simulation complete." in await result.text()


async def sockets(platform):
    with cluster() as (nodes, users, db, _):
        async with aiohttp.ClientSession(cookie_jar=aiohttp.DummyCookieJar()) as client:
            admin, member, _, grant, _ = await setup(client, nodes, users, platform)
            await admin.api("admin/adjustments", dict(owner_id=(await member.api("me"))["id"],
                change=dict(currency="USD", amount="200"), reason="parallel functions"), status=201)
            headers = {"x-api-key":grant["delivery"]}
            group = grant["identity"]["group_ids"][0]
            wrong = "compatible" if platform == "simulated" else "simulated"
            await admin.api("admin/accounts", dict(name="mismatch", platform=wrong, access_mode="local",
                group_ids=[group], capacity=1, enabled=True, cost_multiplier="0.5"), status=400)
            assert db.execute("select count(*) from accounts").fetchone() == (2,)
            for operation, transports in [("chat",["json","sse"]), ("responses",["json","sse","ws"]),
                                           ("messages",["json","sse"]), ("live",["ws"])]:
                catalog = await member.api(f"capabilities?group_id={group}&operation={operation}")
                assert [t for e in catalog["entries"] for t in e["transports"]] == transports
                for entry in catalog["entries"]:
                    assert entry["platform"] == platform and entry["billable"] and entry["protocols"] == [operation]
                for transport in ("json", "sse", "ws"):
                    preview = dict(operation=operation, group_id=group, model="local",
                                   transport=transport, required_features=["tools"])
                    await admin.api("admin/routes/preview", preview, status=200 if transport in transports else 422)
            await admin.api("admin/routes/preview", dict(preview, required_features=["audio"]), status=422)
            assert not db.execute("select 1 from calls").fetchone()
            await tools(client, member, headers, platform, db)
            continued = []
            for index, node in enumerate(nodes):
                async with client.ws_connect(base(node)+"/v1/responses", headers=headers) as ws:
                    for turn, declarations in [("text", []), ("functions", RESPONSE_TOOLS), ("results", RESPONSE_TOOLS)]:
                        await ws.send_json(dict(type="response.create", event_id=turn,
                                           response=dict(model="local", input=continued if turn=="results" else "hello", tools=declarations)))
                        event = await ws.receive_json(timeout=6)
                        if index:
                            assert event["error"]["code"] == "conflict"
                            continue
                        assert event["type"] == "response.created"
                        for seq in range(1, 16):
                            event = await ws.receive_json(timeout=6)
                            assert event["sequence_number"] == seq
                            if event["type"] == "response.completed":
                                break
                        assert event["type"] == "response.completed"
                        output = event["response"]["output"]
                        if turn == "functions":
                            check_response(output)
                            continued = [dict(role="user", content="hello"), *output,
                                *[dict(type="function_call_output", call_id=c["call_id"], output=c["name"]) for c in output]]
                        else:
                            assert output[0]["content"][0]["text"] == "Simulation complete."
            live_path = "/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent"
            for declarations in [[], FUNCTIONS]:
                async with client.ws_connect(member.origin+live_path, headers=headers) as ws:
                    config = dict(model="models/local")
                    if declarations:
                        await ws.send_json(dict(setup=dict(config, tools=[dict(functionDeclarations=FUNCTIONS*2)])))
                        assert "error" in await ws.receive_json(timeout=6)
                        config["tools"] = [dict(functionDeclarations=declarations)]
                    await ws.send_json(dict(setup=config))
                    assert "setupComplete" in await ws.receive_json(timeout=6)
                    live = dict(requestId="functions" if declarations else "text",
                                clientContent=dict(turns=[dict(role="user",parts=[dict(text="hi")])],turnComplete=True))
                    await ws.send_json(live)
                    event = await ws.receive_json(timeout=6)
                    if declarations:
                        calls = event["toolCall"]["functionCalls"]
                        check_functions(calls)
                    else:
                        assert event["serverContent"]["modelTurn"]["parts"][0]["text"] == "Simulation complete."
                    event = await ws.receive_json(timeout=6)
                    assert event["serverContent"]["turnComplete"] and event["usageMetadata"]["responseTokenCount"] == 8
                    await ws.send_json(live)
                    assert (await ws.receive_json(timeout=6))["error"]["code"] == "conflict"
                    if declarations:
                        replies = [dict(id=c["id"], name=c["name"], response=dict(output=c["name"]))
                                   for c in reversed(calls)]
                        for batch in [replies[:1], replies[:1]*2, [dict(replies[0], name="lookup"), replies[1]],
                                      [dict(replies[0], response=dict(output=1)), replies[1]], replies]:
                            await ws.send_json(dict(requestId="results", toolResponse=dict(functionResponses=batch)))
                            event = await ws.receive_json(timeout=6)
                            if batch != replies:
                                assert event["error"]["code"] == "invalid_input"
                                continue
                            assert event["serverContent"]["modelTurn"]["parts"][0]["text"] == "Simulation complete."
                            assert (await ws.receive_json(timeout=6))["serverContent"]["turnComplete"]
                        await ws.send_json(dict(requestId="again", toolResponse=dict(functionResponses=replies)))
                        assert "error" in await ws.receive_json(timeout=6)
            # A fresh socket on the other replica has no pending arguments.
            # It can continue only from a complete, client-supplied history.
            turns = [*live["clientContent"]["turns"],
                     dict(role="model", parts=[dict(functionCall=c) for c in calls]),
                     dict(role="user", parts=[dict(functionResponse=r) for r in replies])]
            continuation = dict(requestId="resume", clientContent=dict(turns=turns, turnComplete=True))
            async with client.ws_connect(base(nodes[0])+live_path, headers=headers) as ws:
                await ws.send_json(dict(setup=config))
                assert "setupComplete" in await ws.receive_json(timeout=6)
                await ws.send_json(dict(requestId="resume", toolResponse=dict(functionResponses=replies)))
                assert "error" in await ws.receive_json(timeout=6)
                await ws.send_json(continuation)
                assert (await ws.receive_json(timeout=6))["serverContent"]["modelTurn"]["parts"][0]["text"] == "Simulation complete."
                assert (await ws.receive_json(timeout=6))["serverContent"]["turnComplete"]
                assert db.execute("select booked,held from wallets where booked>0").fetchone() == (12,0)
                await ws.send_json(continuation)
                replay = (await ws.receive_json(timeout=6))["error"]["code"]
                assert replay == "conflict", replay
                # A genuinely new turn is refused and must not consume its id.
                retry = dict(continuation, requestId="retry")
                await ws.send_json(retry)
                assert (await ws.receive_json(timeout=6))["error"]["code"] == "unsatisfied"
                await admin.api("admin/adjustments", dict(owner_id=(await member.api("me"))["id"],
                    change=dict(currency="USD", amount="18"), reason="retry after funding"), status=201)
                async with client.ws_connect(member.origin+live_path, headers=headers) as peer:
                    await peer.send_json(dict(setup=config))
                    assert "setupComplete" in await peer.receive_json(timeout=6)
                    await asyncio.gather(ws.send_json(retry), peer.send_json(retry))
                    first = await asyncio.gather(ws.receive_json(timeout=6), peer.receive_json(timeout=6))
                    winner, = [i for i, event in enumerate(first) if "serverContent" in event]
                    assert "modelTurn" in first[winner]["serverContent"]
                    assert first[1-winner]["error"]["code"] == "conflict"
                    final = await (ws, peer)[winner].receive_json(timeout=6)
                    assert final["serverContent"]["turnComplete"]
                db.execute("update grants set active=false")
                await ws.send_json(dict(continuation, requestId="revoked"))
                assert (await ws.receive_json(timeout=6))["error"]["code"] == "unauthenticated"
            assert db.execute("""select count(*),sum(c.amount) from calls c join attempts a on c.output_attempt=a.id
                join accounts ac on a.account_id=ac.id where c.state='settled' and ac.platform=%s""",(platform,)).fetchone() == (17,306)
            assert db.execute("select count(*) from socket_turns").fetchone() == (8,)
            assert not db.execute("select 1 from slot").fetchone()
            print(platform, "parallel calls and results, JSON/SSE, WS, Live, replay and revocation passed")


if __name__ == "__main__":
    for platform in ("simulated", "compatible"):
        asyncio.run(exercise(platform))
        asyncio.run(sockets(platform))
