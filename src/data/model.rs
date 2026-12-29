use serde::{Deserialize, Serialize};

// Mission individuelle d'un projet.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct SubMission {
    #[serde(default)]
    pub(crate) id: u64,
    pub(crate) stage: String,
    #[serde(default)]
    pub(crate) valuation: f64,
    #[serde(default)]
    pub(crate) hours: u32,
}

// Projet suivi par l'application.
// Les sous-missions prennent le pas sur les compteurs directs du projet lorsqu'elles existent.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Project {
    #[serde(default)]
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) valuation: f64,
    pub(crate) hours: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) notes: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) sub_missions: Vec<SubMission>,
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct ProjectTotals {
    pub(crate) hours: u64,
    pub(crate) valuation: f64,
    worked_valuation: f64,
}

impl ProjectTotals {
    pub(crate) fn hourly_rate(&self) -> Option<f64> {
        if self.hours > 0 {
            Some(self.worked_valuation / self.hours as f64)
        } else {
            None
        }
    }
}

// Normalise les accents afin d'obtenir un classement alphabétique lisible en français.
fn alphabetical_key(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .fold(String::new(), |mut key, character| {
            match character {
                'à' | 'á' | 'â' | 'ä' | 'ã' | 'å' => key.push('a'),
                'æ' => key.push_str("ae"),
                'ç' => key.push('c'),
                'è' | 'é' | 'ê' | 'ë' => key.push('e'),
                'ì' | 'í' | 'î' | 'ï' => key.push('i'),
                'ñ' => key.push('n'),
                'ò' | 'ó' | 'ô' | 'ö' | 'õ' => key.push('o'),
                'œ' => key.push_str("oe"),
                'ù' | 'ú' | 'û' | 'ü' => key.push('u'),
                'ý' | 'ÿ' => key.push('y'),
                character => key.push(character),
            }
            key
        })
}

// Calcule en un parcours les compteurs d'un projet, en conservant la priorité des missions.
fn project_totals(project: &Project) -> ProjectTotals {
    if project.sub_missions.is_empty() {
        return ProjectTotals {
            hours: u64::from(project.hours),
            valuation: project.valuation,
            worked_valuation: if project.hours > 0 {
                project.valuation
            } else {
                0.0
            },
        };
    }

    project
        .sub_missions
        .iter()
        .fold(ProjectTotals::default(), |mut totals, mission| {
            totals.hours += u64::from(mission.hours);
            totals.valuation += mission.valuation;
            if mission.hours > 0 {
                totals.worked_valuation += mission.valuation;
            }
            totals
        })
}

// Agrège les valeurs et prépare l’ordre d’affichage pour un instantané des projets.
pub(crate) struct ProjectOverview {
    pub(crate) totals: ProjectTotals,
    rows: Vec<(usize, ProjectTotals)>,
}

impl ProjectOverview {
    pub(crate) fn new(projects: &[Project]) -> Self {
        let mut totals = ProjectTotals::default();
        let mut rows = Vec::with_capacity(projects.len());
        for (index, project) in projects.iter().enumerate() {
            let project_totals = project_totals(project);
            totals.hours += project_totals.hours;
            totals.valuation += project_totals.valuation;
            totals.worked_valuation += project_totals.worked_valuation;
            rows.push((index, project_totals));
        }
        rows.sort_by_cached_key(|(index, _)| alphabetical_key(&projects[*index].name));
        Self { totals, rows }
    }

    pub(crate) fn rows(&self, descending: bool) -> impl Iterator<Item = &(usize, ProjectTotals)> {
        let mut rows = self.rows.iter();
        std::iter::from_fn(move || {
            if descending {
                rows.next_back()
            } else {
                rows.next()
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_totals_preserve_mission_priority_and_worked_value_rules() {
        let projects = [
            Project {
                name: "Zulu".to_owned(),
                valuation: 100.0,
                hours: 2,
                ..Project::default()
            },
            Project {
                name: "Alpha".to_owned(),
                valuation: 1_000.0,
                hours: 20,
                sub_missions: vec![
                    SubMission {
                        id: 1,
                        stage: "Esquisse".to_owned(),
                        valuation: 50.0,
                        hours: 1,
                    },
                    SubMission {
                        id: 2,
                        stage: "Projet".to_owned(),
                        valuation: 200.0,
                        hours: 0,
                    },
                ],
                ..Project::default()
            },
        ];

        assert_eq!(
            project_totals(&projects[0]),
            ProjectTotals {
                hours: 2,
                valuation: 100.0,
                worked_valuation: 100.0,
            }
        );
        assert_eq!(
            project_totals(&projects[1]),
            ProjectTotals {
                hours: 1,
                valuation: 250.0,
                worked_valuation: 50.0,
            }
        );
        assert_eq!(project_totals(&projects[1]).hourly_rate(), Some(50.0));
        assert_eq!(project_totals(&Project::default()).hourly_rate(), None);
        let overview = ProjectOverview::new(&projects);
        assert_eq!(overview.totals.hourly_rate(), Some(50.0));
        assert_eq!(
            overview.totals,
            ProjectTotals {
                hours: 3,
                valuation: 350.0,
                worked_valuation: 150.0,
            }
        );
        assert_eq!(
            overview
                .rows(false)
                .map(|(index, _)| projects[*index].name.as_str())
                .collect::<Vec<_>>(),
            ["Alpha", "Zulu"]
        );
        assert_eq!(
            overview
                .rows(true)
                .map(|(index, _)| projects[*index].name.as_str())
                .collect::<Vec<_>>(),
            ["Zulu", "Alpha"]
        );
    }

    #[test]
    fn overview_handles_totals_larger_than_one_hours_counter() {
        let project = Project {
            sub_missions: vec![
                SubMission {
                    hours: u32::MAX,
                    valuation: 100.0,
                    ..SubMission::default()
                },
                SubMission {
                    hours: 2,
                    valuation: 50.0,
                    ..SubMission::default()
                },
            ],
            ..Project::default()
        };
        let projects = [project.clone(), project];
        let overview = ProjectOverview::new(&projects);
        let expected = u64::from(u32::MAX) + 2;
        assert_eq!(overview.rows(false).next().unwrap().1.hours, expected);
        assert_eq!(overview.totals.hours, expected * 2);
    }
}
