use serde::{Deserialize, Serialize};

/// Abaixo disto, abrir outra conexão custa mais do que rende.
const MIN_SEGMENT: u64 = 1024 * 1024;

/// Um trecho visto de fora: na tela e no diário. `end` é o primeiro byte que não é dele.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub start: u64,
    pub position: u64,
    pub end: u64,
}

#[derive(Debug)]
struct Segment {
    start: u64,
    /// Até onde está no disco.
    position: u64,
    /// Até onde a rede já entregou. Fica à frente de `position` enquanto há bloco na fila do disco.
    received: u64,
    end: u64,
    owner: Owner,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    Nobody,
    /// Uma conexão cuida dele e está pedindo ao servidor.
    Requesting,
    /// A conexão dele falhou e espera para tentar de novo.
    Waiting,
    /// O servidor aceitou o pedido e o corpo está chegando.
    Receiving,
    /// O corpo parou de chegar. A conexão ainda é dela: pode voltar ou estourar o prazo de silêncio.
    Silent,
}

/// Os trechos de um download. O índice de um trecho não muda. Eles cobrem `[0, total)` sem
/// buraco nem sobreposição, e há sempre um.
#[derive(Debug)]
pub struct Map {
    segments: Vec<Segment>,
    total: Option<u64>,
}

impl Map {
    /// Trechos iguais, um por conexão. `None` para arquivo de 0 byte, que só existe em fluxo único.
    pub fn in_segments(total: u64, connections: usize) -> Option<Self> {
        if total == 0 {
            return None;
        }
        let count = (total / MIN_SEGMENT).clamp(1, connections.max(1) as u64);
        let size = total / count;
        let segments = (0..count)
            .map(|index| {
                let start = index * size;
                let end = if index + 1 == count { total } else { start + size };
                Segment { start, position: start, received: start, end, owner: Owner::Nobody }
            })
            .collect();
        Some(Self { segments, total: Some(total) })
    }

    /// Um trecho só, do começo ao fim. Sem tamanho conhecido, quem diz onde acaba é `finish`.
    pub fn single_stream(total: Option<u64>) -> Self {
        let end = total.unwrap_or(u64::MAX);
        Self { segments: vec![Segment { start: 0, position: 0, received: 0, end, owner: Owner::Nobody }], total }
    }

    /// Refaz o mapa do diário. `None` se as faixas não cobrem `[0, total)` exatamente.
    pub fn restore(total: u64, spans: &[Span]) -> Option<Self> {
        let mut spans = spans.to_vec();
        spans.sort_unstable_by_key(|span| span.start);
        let mut covered = 0;
        for span in &spans {
            let is_consistent = span.start < span.end && (span.start..=span.end).contains(&span.position);
            if span.start != covered || !is_consistent {
                return None;
            }
            covered = span.end;
        }
        if covered != total || spans.is_empty() {
            return None;
        }
        let segments = spans
            .into_iter()
            .map(|Span { start, position, end }| Segment {
                start,
                position,
                received: position,
                end,
                owner: Owner::Nobody,
            })
            .collect();
        Some(Self { segments, total: Some(total) })
    }

    /// Entrega a uma conexão livre um trecho parado que ainda não acabou; sem nenhum, a metade final
    /// do que mais falta; sem o que dividir, o de quem só está esperando para tentar de novo.
    pub fn assign(&mut self) -> Option<usize> {
        let idle =
            self.segments.iter().position(|segment| segment.owner == Owner::Nobody && segment.received < segment.end);
        let index = idle.or_else(|| self.split()).or_else(|| self.take_over())?;
        self.segments[index].owner = Owner::Requesting;
        Some(index)
    }

    /// Corta a partir do que a rede já entregou, e não do disco: o que está na fila tem dono.
    fn split(&mut self) -> Option<usize> {
        let missing = |segment: &Segment| segment.end - segment.received;
        let largest = (0..self.segments.len()).max_by_key(|&index| missing(&self.segments[index]))?;
        let missing = missing(&self.segments[largest]);
        (missing >= 2 * MIN_SEGMENT).then(|| self.truncate_middle(largest, self.segments[largest].end - missing / 2))
    }

    /// Quem espera pode ter um minuto pela frente. Quem assume ia sair, então o download não perde
    /// conexão. O trecho antigo acaba onde parou, e é assim que o dono descobre.
    fn take_over(&mut self) -> Option<usize> {
        let waiting = self
            .segments
            .iter()
            .position(|segment| segment.owner == Owner::Waiting && segment.received < segment.end)?;
        Some(self.truncate_middle(waiting, self.segments[waiting].received))
    }

    /// O trecho passa a acabar em `start`, e o resto vira um trecho novo.
    fn truncate_middle(&mut self, index: usize, start: u64) -> usize {
        let end = std::mem::replace(&mut self.segments[index].end, start);
        self.segments.push(Segment { start, position: start, received: start, end, owner: Owner::Nobody });
        self.segments.len() - 1
    }

    /// Diz o que a conexão do trecho está fazendo. Quem está recebendo ainda vai chamar `next`: é
    /// com isso que `give_up` conta.
    pub fn mark(&mut self, index: usize, owner: Owner) {
        self.segments[index].owner = owner;
    }

    /// Solta o trecho de uma conexão que o servidor não quer, se há outra recebendo: ela passa por
    /// `next` quando acabar e fica com ele. Sem outra, o trecho continua com quem perguntou.
    pub fn give_up(&mut self, index: usize) -> bool {
        let holds = |owner| matches!(owner, Owner::Receiving | Owner::Silent);
        let spare = self.segments.iter().enumerate().any(|(i, segment)| i != index && holds(segment.owner));
        if spare {
            self.segments[index].owner = Owner::Nobody;
        }
        spare
    }

    /// O que falta pedir à rede: `(posição, end)`. `None` quando o trecho já veio inteiro.
    pub fn missing(&self, index: usize) -> Option<(u64, u64)> {
        let segment = &self.segments[index];
        (segment.received < segment.end).then_some((segment.received, segment.end))
    }

    /// Dá lugar a um bloco que chegou: onde ele começa e quantos bytes cabem no trecho. O que
    /// passa do fim é para descartar.
    pub fn receive(&mut self, index: usize, size: usize) -> (u64, usize) {
        let segment = &mut self.segments[index];
        let position = segment.received;
        let fitting = (segment.end - position).min(size as u64);
        segment.received += fitting;
        (position, fitting as usize)
    }

    /// Registra um bloco escrito no disco e diz se o trecho acabou. Bloco fora de ordem não
    /// avança: o mapa nunca afirma um byte que não está lá.
    pub fn written(&mut self, index: usize, position: u64, size: usize) -> bool {
        let segment = &mut self.segments[index];
        if segment.position == position {
            segment.position += size as u64;
        }
        segment.position == segment.end
    }

    /// O servidor terminou um corpo sem tamanho: o arquivo acaba no último byte recebido.
    pub fn finish(&mut self) {
        if let ([segment], None) = (&mut self.segments[..], self.total) {
            segment.end = segment.received;
            self.total = Some(segment.received);
        }
    }

    pub fn complete(&self) -> bool {
        self.total.is_some() && self.segments.iter().all(|segment| segment.position == segment.end)
    }

    /// Se ainda falta chegar algo e nenhuma conexão está trazendo.
    pub fn stalled(&self) -> bool {
        self.segments.iter().any(|segment| segment.received < segment.end)
            && self.segments.iter().all(|segment| segment.owner != Owner::Receiving)
    }

    pub fn total(&self) -> Option<u64> {
        self.total
    }

    pub fn downloaded(&self) -> u64 {
        self.segments.iter().map(|segment| segment.position - segment.start).sum()
    }

    /// Na ordem em que os trechos nasceram: o que sai de um corte vai para o fim da lista. Trecho
    /// assumido antes do primeiro byte ficou vazio e não aparece.
    pub fn spans(&self) -> Vec<Span> {
        let non_empty = self.segments.iter().filter(|segment| segment.start < segment.end);
        non_empty.map(|&Segment { start, position, end, .. }| Span { start, position, end }).collect()
    }
}

#[cfg(test)]
mod tests {
    use fetchrush_faults::Lottery;

    use super::*;

    const MIB: u64 = 1024 * 1024;

    fn splits(map: &Map) -> Vec<(u64, u64)> {
        map.spans().iter().map(|span| (span.start, span.end)).collect()
    }

    #[test]
    fn segment_count_follows_the_size() {
        let count = |total, connections| Map::in_segments(total, connections).map(|map| map.spans().len());

        assert_eq!(count(0, 8), None);
        assert_eq!(count(1, 8), Some(1));
        assert_eq!(count(MIB + 1, 8), Some(1));
        assert_eq!(count(3 * MIB, 8), Some(3));
        assert_eq!(count(64 * MIB, 8), Some(8));
        assert_eq!(count(64 * MIB, 0), Some(1));
    }

    #[test]
    fn segments_cover_the_file_without_gaps_even_with_an_absurd_total() {
        for total in [1, 10 * MIB + 7, u64::MAX] {
            let splits = splits(&Map::in_segments(total, 7).unwrap());

            assert_eq!((splits[0].0, splits.last().unwrap().1), (0, total));
            assert!(splits.windows(2).all(|pair| pair[0].1 == pair[1].0));
        }
    }

    #[test]
    fn segment_excess_is_discarded() {
        let mut map = Map::in_segments(100, 1).unwrap();
        let index = map.assign().unwrap();

        assert_eq!(map.receive(index, 60), (0, 60));
        assert_eq!(map.receive(index, 60), (60, 40));
        assert_eq!(map.receive(index, 60), (100, 0));
        assert_eq!(map.missing(index), None);
    }

    #[test]
    fn only_counts_what_was_written_and_in_order() {
        let mut map = Map::in_segments(100, 1).unwrap();
        map.receive(0, 100);
        assert_eq!(map.downloaded(), 0);

        assert!(!map.written(0, 60, 40));
        assert_eq!(map.downloaded(), 0);
        assert!(!map.written(0, 0, 60));
        assert!(!map.complete());
        assert!(map.written(0, 60, 40));
        assert!(map.complete());
    }

    #[test]
    fn restores_only_a_journal_that_covers_the_file() {
        let span = |start, position, end| Span { start, position, end };

        let map = Map::restore(100, &[span(50, 70, 100), span(0, 10, 50)]).unwrap();
        assert_eq!((map.downloaded(), map.missing(0)), (30, Some((10, 50))));

        for bad in [
            vec![],
            vec![span(0, 0, 99)],
            vec![span(0, 0, 50), span(51, 51, 100)],
            vec![span(0, 0, 60), span(50, 50, 100)],
            vec![span(0, 101, 100)],
            vec![span(0, 0, 100), span(100, 100, 100)],
        ] {
            assert!(Map::restore(100, &bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn without_size_completes_only_when_the_server_ends() {
        let mut map = Map::single_stream(None);
        map.receive(0, 10);
        map.written(0, 0, 10);
        assert_eq!((map.complete(), map.total()), (false, None));

        map.finish();

        assert_eq!((map.complete(), map.total()), (true, Some(10)));
        assert!(Map::single_stream(Some(0)).complete());
    }

    #[test]
    fn free_connection_gets_an_idle_unfinished_segment() {
        let mut map = Map::in_segments(2 * MIB, 2).unwrap();

        assert_eq!([map.assign(), map.assign(), map.assign()], [Some(0), Some(1), None]);
    }

    #[test]
    fn free_connection_takes_the_last_half_of_the_segment_with_most_left() {
        let mut map = Map::in_segments(8 * MIB, 2).unwrap();
        let (fast, slow) = (map.assign().unwrap(), map.assign().unwrap());
        map.receive(fast, 4 * MIB as usize);
        map.receive(slow, MIB as usize);

        let new = map.assign().unwrap();

        // Nada disso chegou ao disco: o corte respeita o que está na fila.
        assert_eq!(map.missing(slow), Some((5 * MIB, 6 * MIB + MIB / 2)));
        assert_eq!(map.missing(new), Some((6 * MIB + MIB / 2, 8 * MIB)));
        assert_eq!(map.assign(), None, "1,5 MiB não vale outra conexão");
    }

    #[test]
    fn splits_from_2_mib_and_not_before() {
        for (total, splits) in [(2 * MIB, true), (2 * MIB - 1, false)] {
            let mut map = Map::in_segments(total, 1).unwrap();
            map.assign();

            assert_eq!(map.assign().is_some(), splits, "{total}");
        }
    }

    #[test]
    fn only_gives_up_the_segment_if_another_connection_will_take_it() {
        let mut map = Map::in_segments(2 * MIB, 2).unwrap();
        let (one, other) = (map.assign().unwrap(), map.assign().unwrap());
        assert!(!map.give_up(one), "a outra também está só pedindo");

        map.mark(other, Owner::Receiving);

        assert!(map.give_up(one));
        map.receive(other, MIB as usize);
        map.mark(other, Owner::Requesting);
        assert_eq!(map.assign(), Some(one));
        assert!(!map.give_up(one));
    }

    #[test]
    fn free_connection_takes_the_segment_of_a_waiting_owner_who_finds_out() {
        let mut map = Map::in_segments(2 * MIB, 2).unwrap();
        let (stopped_midway, not_started) = (map.assign().unwrap(), map.assign().unwrap());
        map.receive(stopped_midway, 100);
        assert_eq!(map.assign(), None, "quem está pedindo fica com o trecho");
        map.mark(stopped_midway, Owner::Waiting);
        map.mark(not_started, Owner::Waiting);

        let taken_over = [(); 2].map(|()| map.assign().unwrap());

        assert_eq!(taken_over.map(|index| map.missing(index)), [Some((100, MIB)), Some((MIB, 2 * MIB))]);
        assert_eq!([stopped_midway, not_started].map(|index| map.missing(index)), [None, None]);
        assert_eq!(map.assign(), None, "cada trecho é assumido uma vez");
        assert_eq!(splits(&map), [(0, 100), (100, MIB), (MIB, 2 * MIB)]);
    }

    /// Regra I7. Sorteia dividir, receber, escrever, desistir, esperar, assumir, terminar e morrer, e confere a cada
    /// passo que os trechos cobrem o arquivo e que cada byte foi escrito uma vez só.
    #[test]
    fn rule_i7_in_10_thousand_random_sequences() {
        for seed in 0..10_000 {
            let mut lottery = Lottery(seed);
            let mut until = |cap: u64| lottery.next_u64() % cap;
            let cap = [1, MIB, 40 * MIB][until(3) as usize];
            let total = 1 + until(cap);
            let mut map = Map::in_segments(total, 1 + until(16) as usize).unwrap();
            // Por conexão: o trecho dela e os blocos que estão na fila do disco.
            let mut connections: Vec<Option<usize>> = vec![None; 1 + until(16) as usize];
            let mut queue: Vec<(usize, u64, usize)> = Vec::new();
            let mut written: Vec<(u64, u64)> = Vec::new();
            let mut steps = 0;

            while !map.complete() {
                steps += 1;
                assert!(steps < 10_000, "semente {seed}: não termina");
                let which = until(connections.len() as u64) as usize;
                match (until(20), connections[which]) {
                    (0, _) if steps % 7 == 0 => {
                        map = Map::restore(total, &map.spans()).unwrap();
                        connections.fill(None);
                        queue.clear();
                    }
                    (1..=6, _) if !queue.is_empty() => {
                        let (index, position, size) = queue.remove(0);
                        map.written(index, position, size);
                        written.push((position, position + size as u64));
                    }
                    (7, Some(index)) => {
                        if map.give_up(index) {
                            connections[which] = None;
                        }
                    }
                    (8, Some(index)) => map.mark(index, Owner::Waiting),
                    (_, Some(index)) if map.missing(index).is_some() => {
                        let (position, fitting) = map.receive(index, 1 + until(total / 8 + 1) as usize);
                        queue.push((index, position, fitting));
                        let receiving = map.missing(index).is_some();
                        map.mark(index, if receiving { Owner::Receiving } else { Owner::Requesting });
                    }
                    (_, _) => connections[which] = map.assign(),
                }
                assert!(Map::restore(total, &map.spans()).is_some(), "semente {seed}: buraco ou sobra");
            }
            written.sort_unstable();
            let in_a_row = written.windows(2).all(|pair| pair[0].1 == pair[1].0);
            assert!(in_a_row && written[0].0 == 0 && written.last().unwrap().1 == total, "semente {seed}");
        }
    }
}
