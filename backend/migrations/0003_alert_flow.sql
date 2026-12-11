-- Los flujos de cada alerta: los que nombra la alerta en `flow_ids` y los que
-- traen su `alert_id`. UNION quita los que están en los dos conjuntos.
CREATE VIEW alert_flow AS
    SELECT a.alert_id, f.flow_id
    FROM alert a
    CROSS JOIN LATERAL unnest(a.flow_ids) AS listed(flow_id)
    JOIN flow_alert f ON f.flow_id = listed.flow_id
    UNION
    SELECT f.alert_id, f.flow_id
    FROM flow_alert f
    WHERE f.alert_id IS NOT NULL;
