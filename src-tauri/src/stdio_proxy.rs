pub async fn run_stdio_proxy(agent_id: String, hub_port: u16) -> Result<(), String> {
    tracing::info!(
        agent = %agent_id,
        port = hub_port,
        "Pineburst stdio proxy stub initialized"
    );
    Ok(())
}
