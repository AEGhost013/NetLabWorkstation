//! Servidor MCP por stdio contra la API real.

mod common;
use common::*;

#[test]
fn mcp_stdio_expone_herramientas_y_habla_con_la_api() {
    use std::io::BufRead;

    let server = Server::start("mcp");
    let mut child = Command::new(BIN)
        .args(["mcp", "--port", &server.port.to_string()])
        .env("NETLAB_HOME", &server.home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("lanzar servidor MCP");
    let mut stdin = child.stdin.take().expect("stdin MCP");
    let mut stdout = std::io::BufReader::new(child.stdout.take().expect("stdout MCP"));

    fn exchange(stdin: &mut impl Write, stdout: &mut impl BufRead, message: Value) -> Value {
        let line = format!("{}\n", serde_json::to_string(&message).expect("serializar"));
        stdin.write_all(line.as_bytes()).expect("escribir MCP");
        stdin.flush().expect("flush MCP");
        let mut response = String::new();
        stdout.read_line(&mut response).expect("leer MCP");
        serde_json::from_str(&response).expect("respuesta MCP JSON")
    }

    let init = exchange(
        &mut stdin,
        &mut stdout,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": { "name": "it", "version": "1" } }
        }),
    );
    assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(init["result"]["serverInfo"]["name"], "netlab-workstation");

    // Notificación sin id: no debe haber respuesta; el siguiente id debe responder.
    stdin
        .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n")
        .expect("notificación MCP");
    let list = exchange(
        &mut stdin,
        &mut stdout,
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
    );
    let tools = list["result"]["tools"].as_array().expect("tools");
    assert!(tools.iter().any(|t| t["name"] == "netlab_create_lab"));
    assert!(tools.iter().any(|t| t["name"] == "netlab_add_vm"));
    assert!(tools.iter().any(|t| t["name"] == "netlab_send_vm_serial"));
    assert!(tools.iter().any(|t| t["name"] == "netlab_set_vm_config"));
    assert!(tools
        .iter()
        .any(|t| t["name"] == "netlab_set_vm_shared_folders"));

    let call_labs = exchange(
        &mut stdin,
        &mut stdout,
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "netlab_list_labs", "arguments": {} }
        }),
    );
    assert_eq!(call_labs["result"]["isError"], false);
    let labs: Value = serde_json::from_str(
        call_labs["result"]["content"][0]["text"]
            .as_str()
            .expect("texto"),
    )
    .expect("labs JSON");
    assert!(labs.as_array().expect("array").is_empty());

    let missing = exchange(
        &mut stdin,
        &mut stdout,
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": { "name": "netlab_get_lab", "arguments": {} }
        }),
    );
    assert_eq!(missing["result"]["isError"], true);

    if userns_available() {
        let created = exchange(
            &mut stdin,
            &mut stdout,
            json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": { "name": "netlab_create_lab", "arguments": { "name": "MCP Test" } }
            }),
        );
        assert_eq!(created["result"]["isError"], false, "crear lab: {created}");
        let lab: Value = serde_json::from_str(
            created["result"]["content"][0]["text"]
                .as_str()
                .expect("texto"),
        )
        .expect("lab JSON");
        let id = lab["id"].as_str().expect("id lab").to_string();

        let state = server.wait_lab(&id, "bridge lab0", |s| {
            s["bridges"].as_array().is_some_and(|b| !b.is_empty())
        });
        assert_eq!(state["lab_id"], id);

        let deleted = exchange(
            &mut stdin,
            &mut stdout,
            json!({
                "jsonrpc": "2.0",
                "id": 6,
                "method": "tools/call",
                "params": { "name": "netlab_delete_lab", "arguments": { "lab_id": id } }
            }),
        );
        assert_eq!(deleted["result"]["isError"], false, "borrar lab: {deleted}");
    }

    drop(stdin);
    let status = child.wait().expect("esperar MCP");
    assert!(
        status.success(),
        "el servidor MCP debe salir limpio al cerrar stdin"
    );
}

#[test]
fn mcp_descubre_el_puerto_publicado_por_el_backend() {
    use std::io::BufRead;

    let server = Server::start("mcp-discovery");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if std::fs::read_to_string(server.home.join("backend.port"))
            .ok()
            .and_then(|v| v.trim().parse::<u16>().ok())
            == Some(server.port)
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "el backend no publicó <home>/backend.port a tiempo"
        );
        std::thread::sleep(Duration::from_millis(30));
    }

    // El puerto configurado no corresponde al backend; el MCP debe usar
    // backend.port del mismo NETLAB_HOME.
    let mut child = Command::new(BIN)
        .args(["mcp", "--port", "1"])
        .env("NETLAB_HOME", &server.home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("lanzar servidor MCP con puerto incorrecto");
    let mut stdin = child.stdin.take().expect("stdin MCP");
    let mut stdout = std::io::BufReader::new(child.stdout.take().expect("stdout MCP"));
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": { "name": "netlab_list_labs", "arguments": {} }
    });
    writeln!(stdin, "{}", serde_json::to_string(&request).unwrap()).unwrap();
    stdin.flush().unwrap();
    let mut response = String::new();
    stdout.read_line(&mut response).expect("respuesta MCP");
    let response: Value = serde_json::from_str(&response).expect("JSON MCP");
    assert_eq!(
        response["result"]["isError"], false,
        "el MCP no descubrió el backend: {response}"
    );
    drop(stdin);
    assert!(child.wait().expect("esperar MCP").success());
}
