-- Historial de una alerta: cambios de estado y notas.
CREATE TABLE alert_event (
    event_id    BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- Aquí sí hay clave foránea: el evento lo crea el panel sobre una alerta que existe.
    alert_id    UUID NOT NULL REFERENCES alert,
    ts          TIMESTAMPTZ NOT NULL DEFAULT now(),
    username    TEXT NOT NULL,
    -- Los dos, o ninguno si solo es una nota.
    from_status TEXT,
    to_status   TEXT,
    note        TEXT,
    CHECK ((from_status IS NULL) = (to_status IS NULL)),
    CHECK (to_status IS NOT NULL OR note IS NOT NULL)
);
CREATE INDEX alert_event_alert_id_idx ON alert_event (alert_id, event_id);

-- El historial no se edita ni se borra, ni siquiera por un error del backend.
CREATE FUNCTION reject_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'el historial de alertas no se puede modificar';
END
$$;
CREATE TRIGGER alert_event_is_permanent
    BEFORE UPDATE OR DELETE OR TRUNCATE ON alert_event
    FOR EACH STATEMENT EXECUTE FUNCTION reject_change();
