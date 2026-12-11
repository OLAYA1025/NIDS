-- Historial de cada alerta: cambios de estado y notas del panel.
-- Nunca se borra ni se edita (diseño de la Fase 2): un disparador lo impide
-- en la propia base de datos, por si algún día alguien lo intenta por error.

CREATE TABLE alert_event (
    id       BIGSERIAL PRIMARY KEY,
    alert_id UUID NOT NULL REFERENCES alert (alert_id),
    kind     TEXT NOT NULL CHECK (kind IN ('estado', 'nota')),
    status   TEXT CHECK (status IN ('nueva', 'revisada', 'falsa_alarma')),
    note     TEXT,
    username TEXT NOT NULL,
    at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Un cambio de estado lleva estado (y nota opcional); una nota, texto.
    CHECK ((kind = 'estado' AND status IS NOT NULL) OR (kind = 'nota' AND note IS NOT NULL))
);

CREATE INDEX alert_event_alert_idx ON alert_event (alert_id, at);

CREATE FUNCTION alert_event_is_append_only() RETURNS trigger AS $$
BEGIN
    RAISE EXCEPTION 'alert_event no se puede modificar ni borrar';
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER alert_event_append_only
    BEFORE UPDATE OR DELETE ON alert_event
    FOR EACH ROW EXECUTE FUNCTION alert_event_is_append_only();
